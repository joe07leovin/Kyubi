// A slot that hosts one installed visualiser. The visualiser runs in a sandboxed frame with only
// `allow-scripts` (an opaque origin: no cookies, no storage, no access to this page) and the
// front door serves its page with a policy that allows no network. Messages are taken only from
// that frame, checked against the contract and rate-limited; the slot gives the visualiser
// only the data it declared, for the signals and range the person chose.
import { useEffect, useRef, useState } from 'react';
import { useEngine } from '../app/engine';
import { en } from '../strings/en';
import { Refused, type Client } from '../api/client';
import type { ReadingView } from '../api/types';
import { CONTRACT, LIMITS, fromVisualiser, rateLimiter, type Manifest, type SignalLabel, type Take, type ToVisualiser } from './contract';
import { after, every } from '../lib/timers';

/** The design tokens a visualiser draws with: values from the page, never its own colours. */
export const THEME_TOKENS = [
  '--bg-1', '--bg-2', '--bg-3', '--fg-1', '--fg-2', '--fg-3', '--edge-2', '--signal', '--gilt', '--sage', '--blued',
  '--cat-1', '--cat-2', '--cat-3', '--cat-4', '--cat-5', '--cat-6', '--cat-7', '--chart-mark-edge',
  // Type and space: a visualiser sets text and spacing with the screen's own tokens.
  '--type-caption', '--type-label', '--font-data', '--weight-regular',
  '--space-1', '--space-2', '--space-3', '--space-4', '--space-7', '--row', '--rule', '--focus', '--radius-sm',
] as const;

/** How long a visualiser may take to say it is ready before the slot says it did not start. */
const START_MS = 5000;

export interface View {
  readonly signals: readonly SignalLabel[];
  /** The range for time series; null for "latest" data. */
  readonly from_ms: number;
  readonly to_ms: number;
  readonly points: number;
}

function theme(): Record<string, string> {
  const style = getComputedStyle(document.documentElement);
  return Object.fromEntries(THEME_TOKENS.map((name) => [name, style.getPropertyValue(name).trim()]));
}

/** The data for one take, from the engine, for this view only. */
/** What a slot reads from the engine. */
export type SlotReads = Pick<Client, 'readings' | 'trend'>;

export async function load(client: SlotReads, take: Take, view: View, signal: AbortSignal, pageItems: number): Promise<unknown> {
  if (view.signals.length === 0) { return take === 'time_series' ? { series: [] } : { items: [] }; }
  if (take === 'time_series') {
    return client.trend({ signals: view.signals.map(({ source, address }) => ({ source, address })), from_ms: view.from_ms, to_ms: view.to_ms, points: view.points }, signal);
  }
  return { items: await latest(client, view.signals, pageItems, signal) };
}

/**
 * The latest reading of each wanted signal: read per source, page by page, until every wanted
 * address of that source is found or its pages end. A big plant's other points never crowd the
 * wanted ones out of one site-wide page.
 */
async function latest(client: SlotReads, signals: readonly SignalLabel[], pageItems: number, signal: AbortSignal): Promise<ReadingView[]> {
  const bySource = new Map<string, Set<string>>();
  for (const { source, address } of signals) {
    const addresses = bySource.get(source) ?? new Set<string>();
    addresses.add(address);
    bySource.set(source, addresses);
  }
  const found: ReadingView[] = [];
  for (const [source, addresses] of bySource) {
    const missing = new Set(addresses);
    let after: string | null = null;
    do {
      const readings = await client.readings({ after, limit: Math.max(1, pageItems) }, signal, source);
      for (const reading of readings.page.items) {
        if (reading.source === source && reading.address !== null && missing.delete(reading.address)) { found.push(reading); }
      }
      after = readings.page.next;
    } while (after !== null && missing.size > 0);
  }
  return found;
}

/** What a visualiser shows when its data is refused, in what is true: a signal the trend read
 * side does not know has no typed values yet (its readings are still raw); "did not answer" only
 * when the engine did not answer. */
export function refusedReason(error: unknown): string {
  if (error instanceof Refused) {
    return error.code === 'not_found' ? en.visualisers.stillRaw : en.refused[error.code];
  }
  return en.visualisers.noAnswer;
}

export function Slot({ manifest, view, label, unavailable }: { readonly manifest: Manifest; readonly view: View; readonly label: string; readonly unavailable: string }) {
  const engine = useEngine();
  const frame = useRef<HTMLIFrameElement>(null);
  const [ready, setReady] = useState<'starting' | 'ready' | 'failed'>('starting');
  const requests = useRef(new Map<number, Take>());
  const viewRef = useRef(view);
  /** Aborts every load for the current view; replaced when the view changes. */
  const viewLoads = useRef(new AbortController());
  /** The number of the newest answer asked for, per request: an older answer is dropped. */
  const asked = useRef(new Map<number, number>());
  /** Requests with a load in flight: a refresh does not ask for them again. */
  const inFlight = useRef(new Set<number>());
  const answerRef = useRef<(request: number, take: Take) => void>(() => undefined);

  useEffect(() => {
    const allow = rateLimiter(LIMITS.messagesPerSecond);
    const stopStart = after(START_MS, () => { setReady((state) => state === 'starting' ? 'failed' : state); });
    const controller = new AbortController();
    const post = (message: ToVisualiser) => {
      // An opaque-origin frame can only be addressed with '*'; it is the frame's own window.
      frame.current?.contentWindow?.postMessage(message, '*');
    };
    const answer = (request: number, take: Take) => {
      const v = viewRef.current;
      const number = (asked.current.get(request) ?? 0) + 1;
      asked.current.set(request, number);
      inFlight.current.add(request);
      const loads = viewLoads.current.signal;
      const stopped = () => controller.signal.aborted || loads.aborted;
      const current = () => !stopped() && asked.current.get(request) === number;
      load(engine.client, take, v, AbortSignal.any([controller.signal, loads]), engine.settings.page_items).then(
        (data) => { if (current()) { post({ kyubi: CONTRACT, type: 'data', request, take, signals: v.signals, from_ms: take === 'time_series' ? v.from_ms : null, to_ms: take === 'time_series' ? v.to_ms : null, now_ms: engine.now(), data }); } },
        (error: unknown) => { if (current()) { post({ kyubi: CONTRACT, type: 'refused', request, reason: refusedReason(error) }); } },
      ).finally(() => { if (asked.current.get(request) === number) { inFlight.current.delete(request); } });
    };
    answerRef.current = answer;
    const listen = (event: MessageEvent) => {
      // Only this slot's frame, only an opaque origin, only within the rate.
      if (event.source !== frame.current?.contentWindow || event.origin !== 'null' || !allow()) { return; }
      const message = fromVisualiser(event.data, manifest);
      if (message === null) { return; }
      if (message.type === 'ready') {
        stopStart();
        setReady('ready');
        post({ kyubi: CONTRACT, type: 'init', theme: theme(), settings: Object.fromEntries(manifest.settings.map((s) => [s.id, s.default])) });
        return;
      }
      requests.current.set(message.request, message.take);
      answer(message.request, message.take);
    };
    window.addEventListener('message', listen);
    // Live: every refresh the last requests are answered again with fresh data.
    const stopRefresh = every(engine.settings.refresh_ms, () => { for (const [request, take] of requests.current) { if (!inFlight.current.has(request)) { answer(request, take); } } });
    return () => { controller.abort(); window.removeEventListener('message', listen); stopStart(); stopRefresh(); };
  }, [engine, manifest]);

  // A changed view (signals, range): the loads for the old view are aborted, and the new view is
  // asked for at once, not at the next refresh.
  useEffect(() => {
    viewRef.current = view;
    viewLoads.current.abort();
    viewLoads.current = new AbortController();
    inFlight.current.clear();
    for (const [request, take] of requests.current) { answerRef.current(request, take); }
  }, [view]);

  return (
    <div className="visualiser-slot" data-visualiser={manifest.id} data-state={ready}>
      {ready === 'failed' ? <p className="caption">{unavailable}</p> : null}
      <iframe
        ref={frame}
        title={label}
        src={`/visualisers/${manifest.id}/${manifest.entry}`}
        sandbox="allow-scripts"
        referrerPolicy="no-referrer"
        loading="lazy"
        hidden={ready === 'failed'}
      />
    </div>
  );
}
