import { useAttention } from '../../app/Faults';
import { useState } from 'react';
import { icons } from '../../app/icons';
import type { ReadingView, SourceState } from '../../api/types';
import { Unavailable } from '../../components/Unavailable';
import { DiscoveryStrip } from '../../components/DiscoveryStrip';
import { SourceCell } from '../../components/SourceCell';
import { FlowMap } from '../../components/FlowMap';
import { useUrlState } from '../../app/url';
import { siteFlow, siteName, useSite, useReadings } from '../../app/site';
import { ViewTabs } from '../../components/ViewTabs';
import { Show } from '../../app/Polled';
import { usePages, useEngine } from '../../app/engine';
import { Age, Freshness, isOld } from '../../components/Age';
import { EmptyState } from '../../components/EmptyState';
import { Pager } from '../../components/Pager';
import { Panel } from '../../components/Panel';
import { Quantity } from '../../components/Quantity';
import { ScreenHeader } from '../../components/ScreenHeader';
import { StatusBadge, type Tone } from '../../components/StatusBadge';
import { Table, type Column } from '../../components/Table';
import { en } from '../../strings/en';

const s = en.sources;
const tones: Record<SourceState, Tone> = { up: 'ok', stale: 'warn', retrying: 'fault', stopped: 'fault', unknown: 'warn' };

export function sourceTone(state: SourceState): Tone {
  return tones[state];
}

/** Columns of the readings table; ages are measured from the moment the page got the answer. */
function readingColumns(now: number, staleAfter: number): readonly Column<ReadingView>[] {
  const r = s.readingColumns;
  return [
    { key: 'point', header: r.point, cell: (x) => <span className="mono">{x.point}</span> },
    { key: 'meaning', header: r.meaning, cell: (x) => x.meaning ?? <span className="help">{s.noMeaning}</span> },
    {
      key: 'value', align: 'end',
      header: r.value,
      cell: (x) => (x.gap === null ? <Quantity value={x.value} unit={x.unit} /> : <StatusBadge tone="fault" label={s.gap(x.gap.cause)} />),
    },
    { key: 'quality', header: r.quality, cell: (x) => (x.gap === null ? (x.quality ?? <span className="help">{s.noQuality}</span>) : null) },
    {
      key: 'at',
      header: r.at,
      cell: (x) => {
        if (x.gap !== null) {
          return (
            <span className="stack">
              <span className="help">{s.gapSince}</span>
              <Age at={x.gap.last_seen_ms} now={now} />
            </span>
          );
        }
        return x.at_ms === null ? null : <Freshness at={x.at_ms} now={now} staleAfter={staleAfter} />;
      },
    },
  ];
}

function readingTone(x: ReadingView, now: number, staleAfter: number): Tone {
  if (x.gap !== null) {
    return 'fault';
  }
  return isOld(x.at_ms, now, staleAfter) ? 'warn' : 'none';
}

function Readings({ source }: { readonly source: string }) {
  const { settings } = useEngine();
  const pages = usePages('readings');
  const [state] = useReadings(source, pages);
  return (
    <Panel title={s.readings}>
      <Show state={state}>
        {(view, at) => {
          if (view.page.items.length === 0) {
            return <EmptyState text={s.readingsEmpty} />;
          }
          const next = view.page.next;
          const rows = view.page.items;
          const allOld = rows.length > 0 && rows.every((row) => row.gap === null && isOld(row.at_ms, at, settings.stale_after_ms));
          return (
            <>
              {rows.length === 0 ? <EmptyState text={s.sourcePageEmpty} /> : null}
              <Table
                density="compact"
                caption={
                  <Pager
                    what={s.readings}
                    index={pages.index}
                    pageItems={settings.page_items}
                    shown={view.page.items.length}
                    total={view.total}
                    onPrevious={pages.index === 0 ? null : pages.previous}
                    onNext={next === null ? null : () => {
                      pages.next(next);
                    }}
                  />
                }
                columns={readingColumns(at, settings.stale_after_ms)}
                rows={rows}
                rowKey={(x) => x.point}
                rowTone={(x) => allOld && x.gap === null ? 'none' : readingTone(x, at, settings.stale_after_ms)}
              />
              {view.not_tracked > 0 ? <p className="panel-foot help">{s.notTracked(view.not_tracked)}</p> : null}
            </>
          );
        }}
      </Show>
    </Panel>
  );
}

const r = en.r2;
export function SourcesScreen() {
  const { settings } = useEngine();
  const attention = useAttention();
  const [tab, setTab] = useUrlState('tab', 'systems');
  const [expanded, setExpanded] = useUrlState('row');
  const [selected, setSelected] = useUrlState('selected');
  const [siteScope, setSiteScope] = useUrlState('site');
  const [help, setHelp] = useState('');
  const [state] = useSite();
  const view = state.kind === 'ready' ? state.data : null;
  const name = view === null ? r.unnamedSite : siteName(view);
  const flow = view === null ? null : siteFlow(view, 'sources');
  const stopped = view?.sources.filter((source) => source.state === 'stopped' || source.state === 'retrying').length ?? 0;
  const tabs = Object.entries(s.tabs).map(([id, label]) => ({ id, label: id === 'missing' && view !== null ? r.missing(view.overview.missing) : label }));
  return <>
    <ScreenHeader title={r.sourcesTitle(name)} sub={view === null ? en.loading : r.summary(view.sources.length + view.not_shown, stopped)} breadcrumb={<span>{r.breadcrumb(en.list([name, view?.overview.site?.purpose ?? '']))}</span>} actions={<div className="acts"><button type="button" className="btn-2" onClick={() => { setHelp('install'); }}>{r.install}</button><button type="button" className={attention.visible ? "btn-2" : "btn"} data-primary={attention.visible ? undefined : true} onClick={() => { setHelp('source'); }}>{r.addSource}</button></div>} />
    <div className="tab-row">
      {view === null ? null : <ViewTabs label={r.siteScope} tabs={[{ id: view.overview.site?.id ?? view.overview.collector, label: name }]} selected={siteScope === '' ? view.overview.site?.id ?? view.overview.collector : siteScope} onSelect={setSiteScope} />}
      <ViewTabs label={s.sections} tabs={tabs} selected={tab} onSelect={setTab} />
    </div>
    {help === '' ? null : <Panel title={r.commandHelp} actions={<button type="button" className="linkish" onClick={() => { setHelp(''); }}>{r.close}</button>}><pre className="panel-body command-help">{help === 'replace' ? en.r3.replaceHelp : view?.overview.command_help[help] ?? en.loading}</pre></Panel>}
    {tab !== 'systems' ? <Panel title={tabs.find((item) => item.id === tab)?.label ?? s.title}><Unavailable /></Panel> : <>
      <Panel title={r.flow}><Show state={state}>{() => flow === null ? null : <FlowMap columns={flow.columns} links={flow.links} selected={selected} onSelect={setSelected} />}</Show></Panel>
      <DiscoveryStrip title={r.discovery}><p className="help">{r.discoveryMissing}</p></DiscoveryStrip>
      <Panel title={s.connections}>
        <Show state={state}>{(view, at) => <>
          {view.sources.length === 0 ? <EmptyState text={s.empty} /> : <Table caption={s.connections} rows={view.sources} rowKey={(source) => source.source}
            rowTone={(source) => tones[source.state] === 'fault' ? 'fault' : 'none'}
            columns={[
              { key: 'source', header: s.columns.source, cell: (source) => <SourceCell icon={icons.sources} name={<button type="button" className="linkish" aria-expanded={expanded === source.source} aria-label={s.expand(source.source)} onClick={() => { setExpanded(expanded === source.source ? '' : source.source); }}><span className="chevron" aria-hidden="true">{expanded === source.source ? en.r3.downChevron : en.r3.rightChevron}</span>{source.source}</button>} detail={source.profile === null ? r.profileMissing : en.list([source.profile.protocol, source.profile.address ?? r.addressMissing])} /> },
              { key: 'profile', header: s.columns.profile, cell: (source) => <SourceCell name={source.profile === null ? r.profileMissing : en.list([source.profile.adapter, source.profile.version])} detail={r.reviewed}><button type="button" className="linkish" onClick={() => { setHelp('replace'); }}>{r.replace}</button></SourceCell> },
              { key: 'last', align: 'end', header: s.columns.last, cell: (source) => source.last_received_ms === null ? s.never : <Freshness at={source.last_received_ms} now={at} staleAfter={settings.stale_after_ms} /> },
              { key: 'state', header: s.columns.state, cell: (source) => <span className="stack"><StatusBadge tone={tones[source.state]} label={s.state[source.state]} />{source.cause}{source.down_since_ms === null ? null : <Age at={source.down_since_ms} now={at} />}{source.next_try_ms === null ? null : <span className="help">{s.nextTry(source.next_try_ms, at)}</span>}</span> },
            ]}
            details={(source) => expanded === source.source ? <Readings key={source.source} source={source.source} /> : null}
          />}
          <DiscoveryStrip title={r.found}><p>{en.unavailable}</p><span className="help">{r.askSource}</span></DiscoveryStrip>
          {view.not_shown > 0 ? <p className="panel-foot help">{s.notShown(view.not_shown)}</p> : null}
        </>}</Show>
      </Panel>
    </>}
  </>;
}
