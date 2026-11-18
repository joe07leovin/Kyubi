import { useState } from 'react';
import type { ReadingView, SourceState, SourceView } from '../../api/types';
import { Show } from '../../app/Polled';
import { usePoll, useEngine } from '../../app/engine';
import { EmptyState } from '../../components/EmptyState';
import { Panel } from '../../components/Panel';
import { StatusBadge, type Tone } from '../../components/StatusBadge';
import { Table, type Column } from '../../components/Table';
import { en } from '../../strings/en';

const tones: Record<SourceState, Tone> = { up: 'ok', stale: 'warn', retrying: 'fault', stopped: 'fault', unknown: 'none' };

export function sourceTone(state: SourceState): Tone {
  return tones[state];
}

const c = en.sources.columns;
const sourceColumns: readonly Column<SourceView>[] = [
  { key: 'source', header: c.source, cell: (s) => <span className="mono">{s.source}</span> },
  { key: 'state', header: c.state, cell: (s) => <StatusBadge tone={tones[s.state]} label={en.sources.state[s.state]} /> },
  {
    key: 'cause',
    header: c.cause,
    cell: (s) => (
      <>
        {s.cause}
        {s.next_try_ms === null ? null : <span className="help">{en.sources.nextTry(s.next_try_ms)}</span>}
      </>
    ),
  },
  { key: 'since', header: c.since, cell: (s) => (s.down_since_ms === null ? null : en.time(s.down_since_ms)) },
  { key: 'last', header: c.last, cell: (s) => (s.last_received_ms === null ? null : en.time(s.last_received_ms)) },
  { key: 'received', header: c.received, cell: (s) => s.received },
];

const r = en.sources.readingColumns;
const readingColumns: readonly Column<ReadingView>[] = [
  { key: 'point', header: r.point, cell: (x) => <span className="mono">{x.point}</span> },
  { key: 'meaning', header: r.meaning, cell: (x) => x.meaning ?? <span className="help">{en.sources.noMeaning}</span> },
  {
    key: 'value',
    header: r.value,
    cell: (x) =>
      x.gap === null ? (
        <span className="mono">{en.sources.value(x.value, x.unit)}</span>
      ) : (
        <StatusBadge tone="warn" label={en.sources.gap(x.gap.cause, x.gap.last_seen_ms)} />
      ),
  },
  { key: 'quality', header: r.quality, cell: (x) => (x.gap === null ? (x.quality ?? <span className="help">{en.sources.noQuality}</span>) : null) },
  { key: 'at', header: r.at, cell: (x) => (x.at_ms === null ? null : en.time(x.at_ms)) },
];

function Readings() {
  const { settings } = useEngine();
  const [after, setAfter] = useState<string | null>(null);
  const [state] = usePoll((client) => client.readings({ after, limit: settings.page_items }), `readings:${after ?? ''}`);
  return (
    <Panel title={en.sources.readings}>
      <Show state={state}>
        {(view) =>
          view.page.items.length === 0 ? (
            <EmptyState text={en.sources.readingsEmpty} />
          ) : (
            <>
              <Table
                caption={en.sources.readingsCount(view.page.items.length, view.total)}
                columns={readingColumns}
                rows={view.page.items}
                rowKey={(x) => x.point}
                isFault={(x) => x.gap !== null}
              />
              <div className="panel-foot acts">
                {view.not_tracked > 0 ? <p className="help">{en.sources.notTracked(view.not_tracked)}</p> : null}
                {view.page.next === null ? null : (
                  <button
                    type="button"
                    className="btn-2"
                    onClick={() => {
                      setAfter(view.page.next);
                    }}
                  >
                    {en.more}
                  </button>
                )}
              </div>
            </>
          )
        }
      </Show>
    </Panel>
  );
}

export function SourcesScreen() {
  const [state] = usePoll((client) => client.sources(), 'sources');
  return (
    <>
      <header>
        <h1 className="h1">{en.sources.title}</h1>
        <p className="sub">{en.sources.sub}</p>
      </header>
      <Panel title={en.sources.title}>
        <Show state={state}>
          {(view) =>
            view.sources.length === 0 ? (
              <EmptyState text={en.sources.empty} />
            ) : (
              <>
                <Table
                  caption={view.sampled_ms === null ? '' : en.sources.sampled(view.sampled_ms)}
                  columns={sourceColumns}
                  rows={view.sources}
                  rowKey={(s) => s.source}
                  isFault={(s) => tones[s.state] === 'fault'}
                />
                {view.not_shown > 0 ? <p className="panel-foot help">{en.sources.notShown(view.not_shown)}</p> : null}
              </>
            )
          }
        </Show>
      </Panel>
      <Readings />
    </>
  );
}
