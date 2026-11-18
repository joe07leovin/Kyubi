import { useState } from 'react';
import type { ReadingView, SourceState, SourceView } from '../../api/types';
import { Banner } from '../../components/Banner';
import { Unavailable } from '../../components/Unavailable';
import { ViewTabs } from '../../components/ViewTabs';
import { SourceFaults } from '../../components/SourceFaults';
import { Show } from '../../app/Polled';
import { usePages, usePoll, useEngine } from '../../app/engine';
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
      key: 'value',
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

function Readings({ source, sources }: { readonly source: string; readonly sources: readonly SourceView[] }) {
  const { settings } = useEngine();
  const pages = usePages();
  const [state] = usePoll((client, signal) => client.readings({ after: pages.after, limit: settings.page_items }, signal), `readings:${pages.after ?? ''}`);
  return (
    <Panel title={s.readings}>
      <Show state={state}>
        {(view, at) => {
          if (view.page.items.length === 0) {
            return <EmptyState text={s.readingsEmpty} />;
          }
          const next = view.page.next;
          // point_of in the existing engine emits "<device> <display name>". Match only
          // unambiguous known identities, never a vendor address or an invented device.
          const rows = view.page.items.filter((row) => {
            const matches = sources.filter((item) => row.point.startsWith(`${item.source} `));
            return matches.length === 1 && matches[0]?.source === source;
          });
          const allOld = rows.length > 0 && rows.every((row) => row.gap === null && isOld(row.at_ms, at, settings.stale_after_ms));
          return (
            <>
              <p className="panel-foot help">{s.pageScope}</p>
              {allOld ? <Banner tone="warn" title={s.oldValues} /> : null}
              {rows.length === 0 ? <EmptyState text={s.sourcePageEmpty} /> : null}
              <Table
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

const sourceTabs = Object.entries(s.tabs).map(([id, label]) => ({ id, label }));

/** V26's systems view: source -> edge -> output, then expandable source rows. */
export function SourcesScreen() {
  const { settings } = useEngine();
  const [tab, setTab] = useState('systems');
  const [expanded, setExpanded] = useState<string | null>(null);
  const [state] = usePoll((client, signal) => client.sources(signal), 'sources');
  const [runtime] = usePoll((client, signal) => client.status(signal), 'sources-runtime');
  return <>
    {state.kind === 'ready' ? <SourceFaults view={state.data} now={state.at} staleAfter={settings.stale_after_ms} /> : null}
    <ScreenHeader title={s.title} sub={s.sub} />
    <ViewTabs label={s.sections} tabs={sourceTabs} selected={tab} onSelect={setTab} />
    {tab !== 'systems' ? <Panel title={sourceTabs.find((item) => item.id === tab)?.label ?? s.title}><Unavailable /></Panel> : <>
      <Panel title={s.flow}>
        <div className="data-flow">
          <section aria-label={s.inputs}><h3 className="h3">{s.inputs}</h3><Show state={state}>{(view) => view.sources.length === 0 ? <EmptyState text={s.empty} /> : <ul className="plain flow-list">{view.sources.map((source) => <li key={source.source} className={`flow-node flow-${tones[source.state]}`}><span>{source.source}</span><StatusBadge tone={tones[source.state]} label={s.state[source.state]} /></li>)}</ul>}</Show></section>
          <section className="flow-edge" aria-label={s.edge}><h3 className="h3">{s.edge}</h3><Show state={runtime}>{(view, at) => <div className="stack"><p>{s.sealed(view.sealed_values)}</p><p>{s.gaps(view.sealed_gaps)}</p><Freshness at={view.at_ms} now={at} staleAfter={settings.stale_after_ms} /></div>}</Show></section>
          <section aria-label={s.outputs}><h3 className="h3">{s.outputs}</h3><Show state={runtime}>{(view, at) => view.faces.length === 0 ? <EmptyState text={s.noOutputs} /> : <ul className="plain flow-list">{view.faces.map((output) => <li key={output.name} className="flow-node"><strong>{output.name}</strong><span>{output.state ?? s.state.unknown}</span>{output.diagnostic === null ? null : <span className="help">{output.diagnostic}</span>}{output.backlog_records === null ? null : <p>{s.backlog(output.backlog_records)}</p>}{output.puback_at_ms === null ? null : <Freshness at={output.puback_at_ms} now={at} staleAfter={settings.stale_after_ms} />}</li>)}</ul>}</Show></section>
        </div>
      </Panel>
      <Panel title={s.connections}>
        <Show state={state}>{(view, at) => view.sources.length === 0 ? <EmptyState text={s.empty} /> : <>
          <Table caption={s.connections} rows={view.sources} rowKey={(source) => source.source}
            rowTone={(source) => tones[source.state] === 'fault' ? 'fault' : 'none'}
            columns={[
              { key: 'source', header: s.columns.source, cell: (source) => <button type="button" className="linkish" aria-expanded={expanded === source.source} aria-label={s.expand(source.source)} onClick={() => { setExpanded(expanded === source.source ? null : source.source); }}>{source.source}</button> },
              { key: 'profile', header: s.columns.profile, cell: () => <span className="help">{en.unavailable}</span> },
              { key: 'last', header: s.columns.last, cell: (source) => source.last_received_ms === null ? s.never : <Freshness at={source.last_received_ms} now={at} staleAfter={settings.stale_after_ms} /> },
              { key: 'state', header: s.columns.state, cell: (source) => <span className="stack"><StatusBadge tone={tones[source.state]} label={s.state[source.state]} />{source.cause}{source.down_since_ms === null ? null : <Age at={source.down_since_ms} now={at} />}{source.next_try_ms === null ? null : <span className="help">{s.nextTry(source.next_try_ms, at)}</span>}</span> },
            ]}
            details={(source) => expanded === source.source ? <Readings key={source.source} source={source.source} sources={view.sources} /> : null}
          />
          {view.not_shown > 0 ? <p className="panel-foot help">{s.notShown(view.not_shown)}</p> : null}
        </>}</Show>
      </Panel>
      <Panel title={s.business}><Unavailable /></Panel>
      <Panel title={s.adapters}><Unavailable /></Panel>
    </>}
  </>;
}
