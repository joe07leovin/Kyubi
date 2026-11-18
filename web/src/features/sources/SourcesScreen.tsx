import type { ReadingView, SourceState, SourceView } from '../../api/types';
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

/** Columns of the connections table; ages are measured from the moment the page got the answer. */
function sourceColumns(now: number, staleAfter: number): readonly Column<SourceView>[] {
  const c = s.columns;
  return [
    { key: 'source', header: c.source, cell: (x) => <span className="mono">{x.source}</span> },
    { key: 'state', header: c.state, cell: (x) => <StatusBadge tone={tones[x.state]} label={s.state[x.state]} /> },
    {
      key: 'cause',
      header: c.cause,
      cell: (x) => (
        <span className="stack">
          {x.cause}
          {x.next_try_ms === null ? null : <span className="help">{s.nextTry(x.next_try_ms, now)}</span>}
        </span>
      ),
    },
    { key: 'since', header: c.since, cell: (x) => (x.down_since_ms === null ? null : <Age at={x.down_since_ms} now={now} />) },
    {
      key: 'last',
      header: c.last,
      cell: (x) => (x.last_received_ms === null ? <span className="help">{s.never}</span> : <Freshness at={x.last_received_ms} now={now} staleAfter={staleAfter} />),
    },
    { key: 'received', header: c.received, align: 'end', cell: (x) => <span className="figure">{en.count(x.received)}</span> },
  ];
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

function Readings() {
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
          return (
            <>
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
                rows={view.page.items}
                rowKey={(x) => x.point}
                rowTone={(x) => readingTone(x, at, settings.stale_after_ms)}
              />
              {view.not_tracked > 0 ? <p className="panel-foot help">{s.notTracked(view.not_tracked)}</p> : null}
            </>
          );
        }}
      </Show>
    </Panel>
  );
}

/** One job: is every connection reading, and what does each point say now. */
export function SourcesScreen() {
  const { settings } = useEngine();
  const [state] = usePoll((client, signal) => client.sources(signal), 'sources');
  return (
    <>
      <ScreenHeader title={s.title} sub={s.sub} />
      <Panel title={s.connections}>
        <Show state={state}>
          {(view, at) =>
            view.sources.length === 0 ? (
              <EmptyState text={s.empty} />
            ) : (
              <>
                <Table
                  caption={
                    view.sampled_ms === null ? (
                      s.connections
                    ) : (
                      <span className="line">
                        <span>{s.sampled}</span>
                        <Freshness at={view.sampled_ms} now={at} staleAfter={settings.stale_after_ms} />
                      </span>
                    )
                  }
                  columns={sourceColumns(at, settings.stale_after_ms)}
                  rows={view.sources}
                  rowKey={(x) => x.source}
                  rowTone={(x) => (tones[x.state] === 'ok' ? 'none' : tones[x.state])}
                />
                {view.not_shown > 0 ? <p className="panel-foot help">{s.notShown(view.not_shown)}</p> : null}
              </>
            )
          }
        </Show>
      </Panel>
      <Readings />
    </>
  );
}
