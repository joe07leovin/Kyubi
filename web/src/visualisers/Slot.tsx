// A slot that hosts one installed visualiser. The visualiser runs in a sandboxed frame with only
// `allow-scripts` (an opaque origin: no cookies, no storage, no access to this page) and the
// front door serves its page with a policy that allows no network. Messages are taken only from
// that frame, checked against the contract and rate-limited; the slot gives the visualiser
// only the data it declared, for the signals and range the person chose.
import { useEffect, useRef, useState } from 'react';
import { useEngine } from '../app/engine';
import type { Client } from '../api/client';
import { CONTRACT, LIMITS, fromVisualiser, rateLimiter, type Manifest, type SignalLabel, type Take, type ToVisualiser } from './contract';

/** The design tokens a visualiser draws with: values from the page, never its own colours. */
export const THEME_TOKENS = [
  '--bg-1', '--bg-2', '--bg-3', '--fg-1', '--fg-2', '--fg-3', '--edge-2', '--signal', '--gilt', '--sage', '--blued',
  '--cat-1', '--cat-2', '--cat-3', '--cat-4', '--cat-5', '--cat-6', '--cat-7',
] as const;

/** How long a visualiser may take to say it is ready before the slot says it did not start. */
const START_MS = 5000;
/** Readings asked for per signal in a view, so the page holds them among other points. */
const READINGS_PER_SIGNAL = 4;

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
export async function load(client: Client, take: Take, view: View, signal: AbortSignal): Promise<unknown> {
  if (view.signals.length === 0) { return take === 'time_series' ? { series: [] } : { items: [] }; }
  if (take === 'time_series') {
    return client.trend({ signals: view.signals.map(({ source, address }) => ({ source, address })), from_ms: view.from_ms, to_ms: view.to_ms, points: view.points }, signal);
  }
  const wanted = new Set(view.signals.map((s) => `${s.source}\u0000${s.address}`));
  const readings = await client.readings({ after: null, limit: Math.max(1, view.signals.length * READINGS_PER_SIGNAL) }, signal);
  return { items: readings.page.items.filter((r) => wanted.has(`${r.source ?? ''}\u0000${r.address ?? ''}`)) };
}

export function Slot({ manifest, view, label, unavailable }: { readonly manifest: Manifest; readonly view: View; readonly label: string; readonly unavailable: string }) {
  const engine = useEngine();
  const frame = useRef<HTMLIFrameElement>(null);
  const [ready, setReady] = useState<'starting' | 'ready' | 'failed'>('starting');
  const requests = useRef(new Map<number, Take>());
  const viewRef = useRef(view);
  useEffect(() => { viewRef.current = view; }, [view]);

  useEffect(() => {
    const allow = rateLimiter(LIMITS.messagesPerSecond);
    const timer = window.setTimeout(() => { setReady((state) => state === 'starting' ? 'failed' : state); }, START_MS);
    const controller = new AbortController();
    const post = (message: ToVisualiser) => {
      // An opaque-origin frame can only be addressed with '*'; it is the frame's own window.
      frame.current?.contentWindow?.postMessage(message, '*');
    };
    const answer = (request: number, take: Take) => {
      const v = viewRef.current;
      load(engine.client, take, v, controller.signal).then(
        (data) => { post({ kyubi: CONTRACT, type: 'data', request, take, signals: v.signals, from_ms: take === 'time_series' ? v.from_ms : null, to_ms: take === 'time_series' ? v.to_ms : null, now_ms: engine.now(), data }); },
        () => { if (!controller.signal.aborted) { post({ kyubi: CONTRACT, type: 'refused', request, reason: 'the engine did not answer' }); } },
      );
    };
    const listen = (event: MessageEvent) => {
      // Only this slot's frame, only an opaque origin, only within the rate.
      if (event.source !== frame.current?.contentWindow || event.origin !== 'null' || !allow()) { return; }
      const message = fromVisualiser(event.data, manifest);
      if (message === null) { return; }
      if (message.type === 'ready') {
        window.clearTimeout(timer);
        setReady('ready');
        post({ kyubi: CONTRACT, type: 'init', theme: theme(), settings: Object.fromEntries(manifest.settings.map((s) => [s.id, s.default])) });
        return;
      }
      requests.current.set(message.request, message.take);
      answer(message.request, message.take);
    };
    window.addEventListener('message', listen);
    // Live: every refresh the last requests are answered again with fresh data.
    const refresh = window.setInterval(() => { for (const [request, take] of requests.current) { answer(request, take); } }, engine.settings.refresh_ms);
    return () => { controller.abort(); window.removeEventListener('message', listen); window.clearTimeout(timer); window.clearInterval(refresh); };
  }, [engine, manifest]);

  // A changed view (signals, range) is sent at once, not at the next refresh.
  useEffect(() => {
    const controller = new AbortController();
    for (const [request, take] of requests.current) {
      load(engine.client, take, view, controller.signal).then((data) => {
        frame.current?.contentWindow?.postMessage({ kyubi: CONTRACT, type: 'data', request, take, signals: view.signals, from_ms: take === 'time_series' ? view.from_ms : null, to_ms: take === 'time_series' ? view.to_ms : null, now_ms: engine.now(), data } satisfies ToVisualiser, '*');
      }, () => undefined);
    }
    return () => { controller.abort(); };
  }, [engine, view]);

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
