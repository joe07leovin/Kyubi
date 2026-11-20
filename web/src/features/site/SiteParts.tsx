// The In, Out and Kept tabs of the Site: the boxes at the left, the picked one in full at the
// right (v27 site-in.html, site-out.html, site-kept.html). Only what Kyubi holds is shown.
import type { ReactNode } from 'react';
import { useEngine } from '../../app/engine';
import { useUrlState } from '../../app/url';
import type { DestinationView, SourceView, SourcesView } from '../../api/types';
import { AdapterIcon } from '../../components/AdapterIcon';
import { Age } from '../../components/Age';
import { DetailList } from '../../components/DetailList';
import { EmptyState } from '../../components/EmptyState';
import { EndList, type FlowEnd } from '../../components/SiteFlow';
import { StatusBadge } from '../../components/StatusBadge';
import { en } from '../../strings/en';
import { outputEnd, sourceEnd, tone } from './flow';
import { Readings } from './Readings';

const t = en.site;
const s = en.source;
const f = s.facts;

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
function Head({ end }: { readonly end: FlowEnd }) {
  return (
    <div className="detail-head">
      <h2 className="detail-name"><AdapterIcon paths={end.icon} />{end.name}<small>{end.kind}</small></h2>
      <StatusBadge tone={tone(end.state)} label={t.states[end.state]} />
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
  return <>
    <Head end={end} />
    {source.cause === null ? null : <p className="field-problem">{source.cause}</p>}
    <div className="cols3">
      <section aria-labelledby="source-now">
        <h3 id="source-now" className="caption">{s.now}</h3>
        <DetailList rows={[
          { label: f.last, value: source.last_received_ms === null ? t.never : <Age at={source.last_received_ms} now={at} /> },
          { label: f.received, value: <span className="figure">{en.count(source.received)}</span> },
          ...(source.down_since_ms === null ? [] : [{ label: f.downSince, value: <Age at={source.down_since_ms} now={at} /> }]),
          ...(source.next_try_ms === null ? [] : [{ label: f.nextTry, value: <span className="figure">{en.when(source.next_try_ms, at)}</span> }]),
        ]} />
      </section>
      <section aria-labelledby="source-plant">
        <h3 id="source-plant" className="caption">{s.plant}</h3>
        <DetailList rows={[
          { label: f.protocol, value: p?.protocol ?? en.r2.profileMissing },
          { label: f.address, value: <span className="mono">{p?.address ?? en.r2.addressMissing}</span> },
          { label: f.tags, value: <span className="figure">{en.count(p?.tags ?? 0)}</span> },
          { label: f.access, value: f.readOnly },
        ]} />
      </section>
      <section aria-labelledby="source-package">
        <h3 id="source-package" className="caption">{s.pkg}</h3>
        <DetailList rows={[
          { label: f.adapter, value: <span className="mono">{p?.adapter ?? en.r2.profileMissing}</span> },
          { label: f.version, value: <span className="figure">{p?.version ?? en.absent}</span> },
          { label: f.enabled, value: p === null ? en.absent : p.enabled ? f.yes : f.no },
        ]} />
      </section>
    </div>
    <Readings key={source.source} source={source.source} />
  </>;
}

export function Outbound({ view, at }: { readonly view: SourcesView; readonly at: number }) {
  const ends = view.overview.outputs.map((o) => outputEnd(o, at));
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

function Output({ output, end, at }: { readonly output: DestinationView; readonly end: FlowEnd; readonly at: number }) {
  const p = output.profile;
  return <>
    <Head end={end} />
    {output.cause === null ? null : <p className="field-problem">{output.cause}</p>}
    <div className="cols3">
      <section aria-labelledby="output-now">
        <h3 id="output-now" className="caption">{s.now}</h3>
        <DetailList rows={[
          { label: t.facts.backlog, value: <span className="figure">{output.backlog === null ? en.r2.unmeasured : en.count(output.backlog)}</span> },
          { label: t.facts.delivered, value: output.at_ms === null ? en.absent : <Age at={output.at_ms} now={at} /> },
        ]} />
      </section>
      <section aria-labelledby="output-other">
        <h3 id="output-other" className="caption">{s.otherSide}</h3>
        <DetailList rows={[
          { label: f.protocol, value: p.protocol },
          { label: f.address, value: <span className="mono">{p.address ?? en.r2.addressMissing}</span> },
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
  return <>
    <div className="detail-head">
      <h2 className="detail-name">{k.log}<small>{k.here}</small></h2>
    </div>
    {o.log_bytes === null ? <EmptyState text={k.unmeasured} /> : (
      <div className="cols3">
        <section aria-labelledby="kept-box">
          <h3 id="kept-box" className="caption">{k.onBox}</h3>
          <DetailList rows={[
            { label: k.size, value: <span className="figure">{k.bytes(o.log_bytes)}</span> },
            ...(o.capacity_bytes === null ? [] : [{ label: k.room, value: <span className="figure">{k.bytes(o.capacity_bytes)}</span> }]),
            ...(o.storage_at_ms === null ? [] : [{ label: k.measured, value: <Age at={o.storage_at_ms} now={at} /> }]),
          ]} />
        </section>
      </div>
    )}
  </>;
}
