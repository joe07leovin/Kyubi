// The In, Out and Kept tabs of the Site: the boxes at the left, the picked one in full at the
// right (v27 site-in.html, site-out.html, site-kept.html). Only what Kyubi holds is shown.
import type { ReactNode } from 'react';
import { useEngine, usePoll } from '../../app/engine';
import { useUrlState } from '../../app/url';
import type { DestinationView, FitView, FlowsView, KeptView, OutputContractView, SourceView, SourcesView } from '../../api/types';
import { AdapterIcon } from '../../components/AdapterIcon';
import { Age } from '../../components/Age';
import { DetailList } from '../../components/DetailList';
import { EndList, type FlowEnd } from '../../components/SiteFlow';
import { StatusBadge } from '../../components/StatusBadge';
import { Truncate } from '../../components/Truncate';
import { en } from '../../strings/en';
import { outputEnd, sourceEnd, tone } from './flow';
import { ReadingList } from './ReadingList';
import { Trends } from './Trends';

const t = en.site;
const s = en.source;
const f = s.facts;

/** The flows read side's figures, once it has answered; none before. */
function useFlows(): FlowsView | null {
  const [flows] = usePoll((client, signal) => client.flows(signal), 'flows');
  return flows.kind === 'ready' ? flows.data : null;
}

/** Boxes at the left, the picked one at the right; the first is picked until another is. */
function Split({ ends, empty, add, children }: {
  readonly ends: readonly FlowEnd[];
  readonly empty: string;
  readonly add: { readonly label: string; readonly href: string };
  readonly children: (id: string) => ReactNode;
}) {
  const [selected, setSelected] = useUrlState('selected');
  const chosen = ends.some((e) => e.id === selected) ? selected : (ends[0]?.id ?? '');
  return (
    <div className="site-split">
      <div className="flow-side">
        <EndList ends={ends} empty={empty} selected={chosen} onSelect={setSelected} />
        <a className="flow-add" href={add.href}>{add.label}</a>
      </div>
      <div className="split-detail">{chosen === '' ? null : children(chosen)}</div>
    </div>
  );
}

/** A picked box's head: its icon, name, what it speaks and how it is now. */
function Head({ end, held = false }: { readonly end: FlowEnd; readonly held?: boolean }) {
  return (
    <div className="detail-head">
      <h2 className="detail-name"><AdapterIcon paths={end.icon} />{end.name}<small>{end.kind}</small></h2>
      <StatusBadge tone={tone(held ? 'held' : end.state)} label={t.states[held ? 'held' : end.state]} />
    </div>
  );
}

export function Inbound({ view, at }: { readonly view: SourcesView; readonly at: number }) {
  const { settings } = useEngine();
  const ends = view.sources.map((x) => sourceEnd(x, at, settings.stale_after_ms));
  return (
    <Split ends={ends} empty={t.noSources} add={{ label: t.addSource, href: '#/setup?step=sources' }}>
      {(id) => {
        const source = view.sources.find((x) => `source:${x.source}` === id);
        const end = ends.find((e) => e.id === id);
        return source === undefined || end === undefined ? null : <Source source={source} end={end} at={at} />;
      }}
    </Split>
  );
}

function Source({ source, end, at }: { readonly source: SourceView; readonly end: FlowEnd; readonly at: number }) {
  const p = source.profile;
  const flow = useFlows()?.sources.find((x) => x.source === source.source);
  return <>
    <Head end={end} />
    <p className="acts">
      <a className="btn-2" href={`#/setup?step=sources&change=${encodeURIComponent(source.source)}`}>{s.changeSettings}</a>
      <span className="help">{s.changeHelp}</span>
    </p>
    {source.cause === null ? null : <p className="field-problem">{source.cause}</p>}
    <div className="cols3">
      <section aria-labelledby="source-now">
        <h3 id="source-now" className="caption">{s.now}</h3>
        <DetailList rows={[
          { label: f.last, value: source.last_received_ms === null ? null : <Age at={source.last_received_ms} now={at} ageFirst /> },
          { label: f.received, value: <span className="figure">{en.count(source.received)}</span> },
          ...(source.down_since_ms === null ? [] : [{ label: f.downSince, value: <Age at={source.down_since_ms} now={at} /> }]),
          ...(source.next_try_ms === null ? [] : [{ label: f.nextTry, value: <span className="figure">{en.when(source.next_try_ms, at)}</span> }]),
          ...(flow === undefined ? [] : [
            // No rate before the source's first whole second (window_s 0).
            ...(flow.window_s === 0 ? [] : [{ label: f.rate, value: <span className="figure" title={f.rateHelp(flow.window_s)}>{f.rateOver(flow.window_readings, flow.window_s)}</span> }]),
            ...(flow.connected_since_ms === null ? [] : [{ label: f.connectedSince, value: <Age at={flow.connected_since_ms} now={at} ageFirst /> }]),
            { label: f.reconnects, value: <span className="figure">{en.count(flow.reconnects_24h)}</span> },
            { label: f.gaps, value: <span className="line"><span className="figure">{en.count(flow.gaps_24h)}</span>{flow.missing_ms_24h === 0 ? null : <span className="help">{f.missingFor(flow.missing_ms_24h)}</span>}</span> },
          ]),
        ]} />
      </section>
      <section aria-labelledby="source-plant">
        <h3 id="source-plant" className="caption">{s.plant}</h3>
        <DetailList rows={[
          { label: f.protocol, value: p?.protocol ?? null },
          { label: f.address, value: p?.address == null ? null : <Truncate text={p.address} mono /> },
          { label: f.tags, value: <span className="figure">{en.count(p?.tags ?? 0)}</span> },
          { label: f.access, value: f.readOnly },
        ]} />
      </section>
      <section aria-labelledby="source-package">
        <h3 id="source-package" className="caption">{s.pkg}</h3>
        <DetailList rows={[
          { label: f.adapter, value: p === null ? null : <span className="mono">{p.adapter}</span> },
          { label: f.version, value: p === null ? null : <span className="figure">{p.version}</span> },
          { label: f.enabled, value: p === null ? null : p.enabled ? f.yes : f.no },
        ]} />
      </section>
    </div>
    <ReadingList key={source.source} source={source.source} />
  </>;
}

export function Outbound({ view, at }: { readonly view: SourcesView; readonly at: number }) {
  const { settings } = useEngine();
  const ends = view.overview.outputs.map((o) => outputEnd(o, at, settings.stale_after_ms));
  return (
    <Split ends={ends} empty={t.noOutputs} add={{ label: t.addOutput, href: '#/setup?step=outputs' }}>
      {(id) => {
        const output = view.overview.outputs.find((o) => `output:${o.id}` === id);
        const end = ends.find((e) => e.id === id);
        return output === undefined || end === undefined ? null : <Output output={output} end={end} at={at} />;
      }}
    </Split>
  );
}

/** This output's map, once the engine has answered; null before, or when it has none. */
function useContract(output: string): OutputContractView | null {
  const [contracts] = usePoll((client, signal) => client.outputContracts(signal), 'output-contracts');
  return contracts.kind === 'ready' ? contracts.data.outputs.find((x) => x.output === output) ?? null : null;
}

const fitTone = { takes_everything: 'ok', loses: 'warn', cant_take: 'fault', unknown: 'none' } as const satisfies Record<FitView['state'], 'ok' | 'warn' | 'fault' | 'none'>;

/** Held or not, and how the map fits the model: the reason, the parts lost and the one fix (design: output-mapping.md §3). */
export function OutputMap({ output, contract }: { readonly output: string; readonly contract: OutputContractView }) {
  const m = s.map;
  const fit = contract.fit;
  const fix = `#/setup?step=outputs&change=${encodeURIComponent(output)}`;
  return (
    <section aria-labelledby="output-map">
      <h3 id="output-map" className="caption">{m.title}</h3>
      {/* Plain text, read in full: the fault banner above is the page's one announcement. */}
      {contract.paused === null ? null : <p className="field-problem"><strong>{m.heldBecause}</strong>{en.r3.colon}{contract.paused}</p>}
      <DetailList rows={[
        { label: m.fit, value: <StatusBadge tone={fitTone[fit.state]} label={m.fits[fit.state]} /> },
        ...(fit.state === 'loses' ? [{ label: m.fits.loses, value: m.loses(fit.parts) }] : []),
        ...(fit.state === 'cant_take' ? [{ label: m.fits.cant_take, value: fit.why }] : []),
      ]} />
      {contract.paused === null && fit.state !== 'cant_take' ? null : <p className="acts"><a className="btn-2" href={fix}>{m.fix}</a><span className="help">{m.fixHelp}</span></p>}
    </section>
  );
}

function Output({ output, end, at }: { readonly output: DestinationView; readonly end: FlowEnd; readonly at: number }) {
  const p = output.profile;
  const flow = useFlows()?.outputs.find((x) => x.output === output.id);
  const contract = useContract(output.id);
  const delivery = [
    ...(flow?.acknowledged == null ? [] : [{ label: f.confirmed, value: <span className="figure">{f.record(flow.acknowledged)}</span> }]),
    ...(output.backlog === null ? [] : [{ label: t.facts.backlog, value: <span className="figure">{en.count(output.backlog)}</span> }]),
    ...(output.at_ms === null ? [] : [{ label: t.facts.delivered, value: <Age at={output.at_ms} now={at} /> }]),
    ...(flow?.records_per_second == null ? [] : [{ label: f.sentPerSecond, value: <span className="figure">{f.perSecond(flow.records_per_second)}</span> }]),
  ];
  const held = contract?.paused != null;
  return <>
    <Head end={end} held={held} />
    {/* A held output's reason is its map's own line below, said once. */}
    {output.cause === null || held ? null : <p className="field-problem">{output.cause}</p>}
    {contract === null ? null : <OutputMap output={output.id} contract={contract} />}
    <div className="cols3 output-facts">
      {delivery.length === 0 ? null : <section aria-labelledby="output-now">
        <h3 id="output-now" className="caption">{s.now}</h3>
        <DetailList rows={delivery} />
      </section>}
      <section aria-labelledby="output-other">
        <h3 id="output-other" className="caption">{s.otherSide}</h3>
        <DetailList rows={[
          { label: f.protocol, value: p.protocol },
          { label: f.address, value: p.address === null ? null : <span className="mono">{p.address}</span> },
          ...(flow === undefined ? [] : [
            ...(flow.sends.shapes.length === 0 ? [] : [{ label: f.sends, value: <span className="mono">{flow.sends.shapes.join(' · ')}</span> }]),
            ...flow.sends.targets.map((target) => ({ label: f.sendsTo(target.label), value: <span className="mono">{target.value}</span> })),
            ...(flow.sends.batch_records === null ? [] : [{ label: f.batch, value: <span className="figure">{f.records(flow.sends.batch_records)}</span> }]),
            { label: f.order, value: f.sealOrder },
          ]),
        ]} />
      </section>
      <section aria-labelledby="output-package">
        <h3 id="output-package" className="caption">{s.pkg}</h3>
        <DetailList rows={[
          { label: f.adapter, value: <span className="mono">{p.adapter}</span> },
          { label: f.version, value: <span className="figure">{p.version}</span> },
          { label: f.enabled, value: p.enabled ? f.yes : f.no },
        ]} />
      </section>
    </div>
  </>;
}

export function Kept({ view, at }: { readonly view: SourcesView; readonly at: number }) {
  const o = view.overview;
  const k = s.kept;
  const [polled] = usePoll((client, signal) => client.kept(signal), 'kept');
  const account: KeptView | null = polled.kind === 'ready' ? polled.data : null;
  return <>
    {/* Data at risk comes first on the tab, above the trends (review 2026-11-29). */}
    {account?.check.state === 'broken' ? <p className="field-problem" role="alert">{k.broken(account.check.at, account.check.reason)}</p> : null}
    <Trends />
    <div className="detail-head">
      <h2 className="detail-name">{k.log}<small>{k.here}</small></h2>
    </div>
    {o.log_bytes === null && account === null ? null : (
      <div className="cols3">
        <section aria-labelledby="kept-box">
          <h3 id="kept-box" className="caption">{k.onBox}</h3>
          <DetailList rows={[
            ...(o.log_bytes === null ? [] : [{ label: k.size, value: <span className="figure">{k.bytes(o.log_bytes)}</span> }]),
            ...(o.capacity_bytes === null ? [] : [{ label: k.room, value: <span className="figure">{k.bytes(o.capacity_bytes)}</span> }]),
            ...(o.storage_at_ms === null ? [] : [{ label: k.measured, value: <Age at={o.storage_at_ms} now={at} /> }]),
            ...(account === null ? [] : [{ label: k.records, value: <span className="figure">{en.count(account.records)}</span> }]),
          ]} />
        </section>
        {account === null ? null : <LogAccount account={account} />}
      </div>
    )}
  </>;
}

/** A record hash as people compare it: its first twelve characters (the whole on hover). */
const HASH_SHOWN = 12;
export function shortHash(hash: string): string {
  return hash.length > HASH_SHOWN ? `${hash.slice(0, HASH_SHOWN)}…` : hash;
}

/** What the sealed log holds, by kind in plant words, and its chain check and newest record. */
function LogAccount({ account }: { readonly account: KeptView }) {
  const k = s.kept;
  const check = account.check;
  return <>
    <section aria-labelledby="kept-holds">
      <h3 id="kept-holds" className="caption">{k.holds}</h3>
      <DetailList rows={account.kinds.map((kind) => ({ label: k.kinds[kind.kind] ?? kind.kind, value: <span className="figure">{en.count(kind.records)}</span> }))} />
    </section>
    <section aria-labelledby="kept-chain">
      <h3 id="kept-chain" className="caption">{k.chain}</h3>
      <DetailList rows={[
        { label: k.check, value: check.state === 'empty' ? k.empty : check.state === 'holds' ? <StatusBadge tone="ok" label={k.holdsFrom(check.from)} /> : <StatusBadge tone="fault" label={k.brokenShort(check.at)} /> },
        ...(account.head === null ? [] : [
          { label: k.head, value: <span className="kept-head"><span className="figure">{k.record(account.head.id)}</span><span className="mono kept-hash" title={account.head.hash}>{shortHash(account.head.hash)}</span></span> },
        ]),
      ]} />
    </section>
  </>;
}
