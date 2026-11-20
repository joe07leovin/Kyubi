// Site: one site at a glance. Each source its own box and arrow into Kyubi, each output its own
// box and arrow out, every arrow with its own state; the machines below; the selected box at
// the right.
import { icons } from '../../app/icons';
import { useAttention } from '../../app/Faults';
import { useEngine, usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { siteName, useSite } from '../../app/site';
import { useUrlState } from '../../app/url';
import type { SourcesView } from '../../api/types';
import { AdapterIcon } from '../../components/AdapterIcon';
import { Age } from '../../components/Age';
import { DetailList } from '../../components/DetailList';
import { EmptyState } from '../../components/EmptyState';
import { ScreenHeader } from '../../components/ScreenHeader';
import { SiteFlow } from '../../components/SiteFlow';
import { StatusBadge } from '../../components/StatusBadge';
import { Table } from '../../components/Table';
import { en } from '../../strings/en';
import { outputEnd, sideSummary, sourceEnd } from './flow';

const t = en.site;

export function SiteScreen() {
  const { settings } = useEngine();
  const [state] = useSite();
  const attention = useAttention();
  const [selected, setSelected] = useUrlState('selected');
  const title = state.kind === 'ready' ? siteName(state.data) : en.nav.site;
  return <>
    <ScreenHeader title={title} />
    <Show state={state}>
      {(view, at) => {
        const ins = view.sources.map((s) => sourceEnd(s, at, settings.stale_after_ms));
        const outs = view.overview.outputs.map((o) => outputEnd(o, at));
        const chosen = selected !== '' ? selected : (ins[0]?.id ?? outs[0]?.id ?? '');
        return <>
          <SiteFlow
            inbound={{ title: t.boxes(t.in, ins.length + view.not_shown), summary: sideSummary(ins), ends: ins, empty: t.noSources, add: { label: t.addSource, href: '#/setup?step=sources', kind: attention.visible ? 'secondary' : 'primary' } }}
            outbound={{ title: t.boxes(t.out, outs.length + view.overview.outputs_not_shown), summary: sideSummary(outs), ends: outs, empty: t.noOutputs, add: { label: t.addOutput, href: '#/setup?step=outputs', kind: 'link' } }}
            hub={<Hub view={view} />}
            selected={chosen}
            onSelect={setSelected}
          />
          <div className="site-lower">
            <Machines />
            <Selected view={view} id={chosen} at={at} />
          </div>
        </>;
      }}
    </Show>
  </>;
}

/** Kyubi itself: what it holds for this site, each part one line. */
function Hub({ view }: { readonly view: SourcesView }) {
  const o = view.overview;
  return <>
    <div className="hub-head"><strong>{t.kyubi}</strong><span className="mono">{en.list([o.collector, siteName(view)])}</span></div>
    <ul className="plain hub-parts">
      <li>{icons.model}<span>{t.model}<small>{t.modelLine(o.assets, o.named)}</small></span>{o.needs_naming > 0 ? <a className="state-warn" href="#/model?tab=naming">{t.uncertain(o.needs_naming)}</a> : <span />}</li>
      <li>{icons.rules}<span>{t.rules}</span><span className="help">{t.notInVersion}</span></li>
    </ul>
    <p className="hub-sec">{t.kept}</p>
    <ul className="plain hub-parts">
      <li>{icons.site}<span>{t.log}<small>{t.logHere}</small></span><span className="figure">{o.log_bytes === null || o.capacity_bytes === null ? en.r2.unmeasured : en.r2.storage(o.log_bytes, o.capacity_bytes)}</span></li>
      <li>{icons.vault}<span>{t.vault}<small>{t.vaultWhere}</small></span><span className="help">{t.notInVersion}</span></li>
    </ul>
  </>;
}

function Machines() {
  const { settings } = useEngine();
  const [state] = usePoll((client, signal) => client.machines({ after: null, limit: settings.page_items }, signal), 'machines:site');
  return (
    <section className="site-machines" aria-labelledby="site-machines">
      <div className="region-head"><h2 id="site-machines" className="caption">{t.machines}</h2><a href="#/model">{t.openModel}</a></div>
      <Show state={state}>
        {(view) => view.page.items.length === 0 ? <EmptyState text={t.noMachines} /> : (
          <Table
            density="compact"
            caption={t.machines}
            rows={view.page.items}
            rowKey={(m) => m.node.id}
            columns={[
              { key: 'machine', header: t.machineColumns.machine, cell: (m) => m.node.label },
              { key: 'kind', header: t.machineColumns.kind, cell: (m) => <span className="help">{m.kind ?? en.r3.noType}</span> },
              { key: 'place', header: t.machineColumns.place, cell: (m) => <span className="help">{m.place || en.r3.noPlace}</span> },
              { key: 'signals', header: t.machineColumns.signals, align: 'end', cell: (m) => <span className="figure">{en.count(m.node.measures)}</span> },
            ]}
          />
        )}
      </Show>
    </section>
  );
}

/** The selected box, at the right: what it speaks, where, and how it is doing. */
function Selected({ view, id, at }: { readonly view: SourcesView; readonly id: string; readonly at: number }) {
  const { settings } = useEngine();
  const source = view.sources.find((s) => `source:${s.source}` === id);
  const output = view.overview.outputs.find((o) => `output:${o.id}` === id);
  const f = t.facts;
  if (source !== undefined) {
    const end = sourceEnd(source, at, settings.stale_after_ms);
    return (
      <aside className="site-detail" aria-label={t.selected(t.in)}>
        <p className="caption">{t.selected(t.in)}</p>
        <h2 className="detail-name"><AdapterIcon />{source.source}</h2>
        <DetailList rows={[
          { label: f.state, value: <StatusBadge tone={tone(end.state)} label={t.states[end.state]} /> },
          { label: f.speaks, value: source.profile?.protocol ?? en.r2.profileMissing },
          { label: f.address, value: <span className="mono">{source.profile?.address ?? en.r2.addressMissing}</span> },
          { label: f.tags, value: <span className="figure">{en.count(source.profile?.tags ?? 0)}</span> },
          { label: f.last, value: source.last_received_ms === null ? t.never : <Age at={source.last_received_ms} now={at} /> },
          { label: f.received, value: <span className="figure">{en.count(source.received)}</span> },
        ]} />
        {source.cause === null ? null : <p className="state-fault">{source.cause}</p>}
        <a href={`#/site/source?source=${encodeURIComponent(source.source)}`}>{t.open(source.source)}</a>
      </aside>
    );
  }
  if (output !== undefined) {
    const end = outputEnd(output, at);
    return (
      <aside className="site-detail" aria-label={t.selected(t.out)}>
        <p className="caption">{t.selected(t.out)}</p>
        <h2 className="detail-name"><AdapterIcon />{output.id}</h2>
        <DetailList rows={[
          { label: f.state, value: <StatusBadge tone={tone(end.state)} label={t.states[end.state]} /> },
          { label: f.speaks, value: output.profile.protocol },
          { label: f.address, value: <span className="mono">{output.profile.address ?? en.r2.addressMissing}</span> },
          { label: f.backlog, value: <span className="figure">{output.backlog === null ? en.r2.unmeasured : en.count(output.backlog)}</span> },
          { label: f.delivered, value: output.at_ms === null ? en.absent : <Age at={output.at_ms} now={at} /> },
        ]} />
        {output.cause === null ? null : <p className="state-fault">{output.cause}</p>}
      </aside>
    );
  }
  return <aside className="site-detail"><EmptyState text={t.pick} /></aside>;
}

const tone = (state: keyof typeof t.states) => (state === 'flowing' ? 'ok' : state === 'stale' ? 'warn' : state === 'down' ? 'fault' : 'none');
