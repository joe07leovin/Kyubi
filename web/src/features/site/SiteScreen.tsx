import { useWaitingTagCount } from '../../app/decisions';
// Site: one site as one screen with tabs (v27 site.html, site-in/out/kept/writes.html).
// Overview: each source its own box and arrow into Kyubi, each output its own box and arrow out,
// every arrow with its own state; the machines below; the selected box at the right. In and Out:
// the boxes at the left, the picked one in full at the right. Kept: the sealed log on this box.
// Writes is not in this version: one tab, marked soon.
import { Icon } from '../../components/Icon';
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
import { SiteFlow, type FlowEnd } from '../../components/SiteFlow';
import { useFaultBanner } from '../../app/FaultBand';
import { StatusBadge } from '../../components/StatusBadge';
import { Truncate } from '../../components/Truncate';
import { Table } from '../../components/Table';
import { TabPanel } from '../../components/TabPanel';
import { en } from '../../strings/en';
import { outputEnd, sideSummary, sourceEnd, tone } from './flow';
import { Kept, Outbound, Inbound } from './SiteParts';
import { Writes } from './Writes';
import { Tags } from '../../app/TagReview';
import { useConceptLabels } from '../../app/Concept';

const t = en.site;
type TabId = keyof typeof t.tabs;
const isTab = (value: string): value is TabId => Object.keys(t.tabs).includes(value);

export function SiteScreen() {
  const [state] = useSite();
  const waitingTags = useWaitingTagCount();
  const [asked, setTab] = useUrlState('tab', 'overview');
  const tab: TabId = isTab(asked) ? asked : 'overview';
  const view = state.kind === 'ready' ? state.data : null;
  const title = view === null ? en.nav.site : siteName(view);
  const banner = useFaultBanner();
  return <>
    <ScreenHeader title={title} />
    {banner}
    <TabPanel placement="page"
      label={t.sections}
      selected={tab}
      onSelect={setTab}
      tabs={[
        { id: 'overview', label: t.tabs.overview },
        { id: 'in', label: t.tabs.in, count: view === null ? undefined : view.sources.length + view.not_shown },
        { id: 'out', label: t.tabs.out, count: view === null ? undefined : view.overview.outputs.length + view.overview.outputs_not_shown },
        { id: 'tags', label: t.tabs.tags, count: waitingTags },
        // Kept is always there: the sealed log's account stands without a size measurement.
        { id: 'kept', label: t.tabs.kept },
        { id: 'writes', label: t.tabs.writes },
      ]}
    >
    <Show state={state}>
      {(data, at) => tab === 'in' ? <Inbound view={data} at={at} />
        : tab === 'out' ? <Outbound view={data} at={at} />
        : tab === 'kept' ? <Kept view={data} at={at} />
        : tab === 'writes' ? <Writes bannered={banner !== null} />
        : tab === 'tags' ? <Tags bannered={banner !== null} />
        : <Overview view={data} at={at} bannered={banner !== null} />}
    </Show>
    </TabPanel>
  </>;
}

/** Worst first: what an operator must look at is picked before they pick (review 2026-11-29). */
const severity = { down: 0, held: 1, stale: 2, unknown: 3, off: 4, flowing: 5 } as const satisfies Record<FlowEnd['state'], number>;
export function worstEnd(ends: readonly FlowEnd[]): FlowEnd | undefined {
  return ends.reduce<FlowEnd | undefined>((worst, end) => worst === undefined || severity[end.state] < severity[worst.state] ? end : worst, undefined);
}

function Overview({ view, at, bannered }: { readonly view: SourcesView; readonly at: number; readonly bannered: boolean }) {
  const { settings } = useEngine();
  const [selected, setSelected] = useUrlState('selected');
  const ins = view.sources.map((s) => sourceEnd(s, at, settings.stale_after_ms));
  const outs = view.overview.outputs.map((o) => outputEnd(o, at, settings.stale_after_ms));
  const worst = worstEnd([...ins, ...outs]);
  const chosen = selected !== '' ? selected : (worst?.id ?? '');
  // One primary: the banner's fix while it shows; the picked failing box's Open when it does not;
  // Add a source only when nothing is down.
  const failing = worst?.state === 'down';
  return <div className="site-overview">
    <SiteFlow
      inbound={{ title: t.boxes(t.in, ins.length + view.not_shown), summary: sideSummary(ins), ends: ins, empty: t.noSources, add: { label: t.addSource, href: '#/setup?step=sources', primary: !bannered && !failing } }}
      outbound={{ title: t.boxes(t.out, outs.length + view.overview.outputs_not_shown), summary: sideSummary(outs), ends: outs, empty: t.noOutputs, add: { label: t.addOutput, href: '#/setup?step=outputs' } }}
      hub={<Hub view={view} />}
      selected={chosen}
      onSelect={setSelected}
    />
    <div className="site-lower">
      <Machines />
      <Selected view={view} id={chosen} at={at} primary={!bannered && failing && chosen === worst.id} />
    </div>
  </div>;
}

/** Kyubi itself: what it holds for this site, each part one line. */
function Hub({ view }: { readonly view: SourcesView }) {
  const o = view.overview;
  return <>
    <div className="hub-head"><strong>{t.kyubi}</strong><Truncate text={en.list([o.collector, siteName(view)])} mono /></div>
    <ul className="plain hub-parts">
      <li><Icon name="model" /><span>{t.model}<small>{t.modelLine(o.assets, o.named)}</small></span>{o.needs_naming > 0 ? <a href="#/site?tab=tags">{t.uncertain(o.needs_naming)}</a> : <span />}</li>
    </ul>
    <ul className="plain hub-parts">
      <li><Icon name="log" /><span>{t.log}<small>{t.logHere}</small></span>{o.log_bytes === null || o.capacity_bytes === null ? <span /> : <a className="figure" href="#/site?tab=kept">{en.r2.storage(o.log_bytes, o.capacity_bytes)}</a>}</li>
    </ul>
  </>;
}

function Machines() {
  const wordOf = useConceptLabels();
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
              { key: 'machine', header: t.machineColumns.machine, cell: (m) => <Truncate text={m.node.label} /> },
              { key: 'kind', header: t.machineColumns.kind, cell: (m) => <span className="help">{m.kind === null ? en.r3.noType : wordOf(m.kind)}</span> },
              { key: 'place', header: t.machineColumns.place, cell: (m) => <span className="help">{m.place || en.r3.noPlace}</span> },
              { key: 'from', header: t.machineColumns.from, cell: (m) => <span className="mono">{m.sources.join(', ')}</span> },
              { key: 'last', header: t.machineColumns.last, cell: (m) => (m.last === null ? null : <span className="figure">{t.lastValue(m.last.value, m.last.unit, m.last.at_ms === null ? '' : en.shortWhen(m.last.at_ms))}</span>) },
              { key: 'signals', header: t.machineColumns.signals, align: 'end', cell: (m) => <span className="figure">{en.count(m.node.measures)}</span> },
            ]}
          />
        )}
      </Show>
    </section>
  );
}

/** The selected box, at the right: what it speaks, where, and how it is doing. */
function Selected({ view, id, at, primary }: { readonly view: SourcesView; readonly id: string; readonly at: number; readonly primary: boolean }) {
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
          { label: f.speaks, value: source.profile?.protocol ?? null },
          { label: f.address, value: source.profile?.address == null ? null : <Truncate text={source.profile.address} mono /> },
          { label: f.tags, value: <span className="figure">{en.count(source.profile?.tags ?? 0)}</span> },
          { label: f.last, value: source.last_received_ms === null ? null : <Age at={source.last_received_ms} now={at} /> },
          { label: f.received, value: <span className="figure">{en.count(source.received)}</span> },
        ]} />
        {/* A cause is read whole: it wraps, never cut (review 2026-11-29). */}
        {source.cause === null ? null : <p className="field-problem">{source.cause}</p>}
        <a className={primary ? 'btn' : undefined} data-primary={primary ? true : undefined} href={`#/site?tab=in&selected=${encodeURIComponent(id)}`}><Truncate text={t.open(source.source)} /></a>
      </aside>
    );
  }
  if (output !== undefined) {
    const end = outputEnd(output, at, settings.stale_after_ms);
    return (
      <aside className="site-detail" aria-label={t.selected(t.out)}>
        <p className="caption">{t.selected(t.out)}</p>
        <h2 className="detail-name"><AdapterIcon />{output.id}</h2>
        <DetailList rows={[
          { label: f.state, value: <StatusBadge tone={tone(end.state)} label={t.states[end.state]} /> },
          { label: f.speaks, value: output.profile.protocol },
          { label: f.address, value: output.profile.address === null ? null : <Truncate text={output.profile.address} mono /> },
          { label: f.backlog, value: output.backlog === null ? null : <span className="figure">{en.count(output.backlog)}</span> },
          { label: f.delivered, value: output.at_ms === null ? null : <Age at={output.at_ms} now={at} /> },
        ]} />
        {output.cause === null ? null : <p className="field-problem">{output.cause}</p>}
        <a className={primary ? 'btn' : undefined} data-primary={primary ? true : undefined} href={`#/site?tab=out&selected=${encodeURIComponent(id)}`}><Truncate text={t.open(output.id)} /></a>
      </aside>
    );
  }
  return <aside className="site-detail"><EmptyState text={t.pick} /></aside>;
}
