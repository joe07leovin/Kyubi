// The readings of one source, a page at a time, each with its value, unit, quality and age.
import { useEngine, usePages } from '../../app/engine';
import { Show } from '../../app/Polled';
import { useReadings } from '../../app/site';
import type { ReadingView } from '../../api/types';
import { Age, Freshness, isOld } from '../../components/Age';
import { EmptyState } from '../../components/EmptyState';
import { Pager } from '../../components/Pager';
import { Panel } from '../../components/Panel';
import { Quantity } from '../../components/Quantity';
import { StatusBadge, type Tone } from '../../components/StatusBadge';
import { Table, type Column } from '../../components/Table';
import { Truncate } from '../../components/Truncate';
import { en } from '../../strings/en';

const s = en.sources;

/** Columns of the readings table; ages are measured from the moment the page got the answer. */
function readingColumns(now: number, staleAfter: number): readonly Column<ReadingView>[] {
  const r = s.readingColumns;
  return [
    { key: 'point', header: r.point, cell: (x) => <span className="reading-tag"><Truncate text={x.point} mono /></span> },
    { key: 'meaning', header: r.meaning, cell: (x) => x.meaning ?? <span className="help">{s.noMeaning}</span> },
    {
      key: 'value', align: 'end',
      header: r.value,
      cell: (x) => (x.gap !== null ? <StatusBadge tone="fault" label={s.gap(x.gap.cause)} /> : <ReadingValue reading={x} />),
    },
    { key: 'quality', header: r.quality, cell: (x) => (x.gap === null ? <ReadingQuality reading={x} /> : null) },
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

/** A value a source sent as its own JSON ({"value": 4.09, "status": ["no_birth_seen"], ...}):
 * the value, the source's status flags and the raw text; null when it is a plain value. */
export function sourceJson(text: string | null): { readonly value: string | null; readonly unit: string | null; readonly flags: readonly string[]; readonly raw: string } | null {
  if (!text?.trimStart().startsWith('{')) { return null; }
  let parsed: unknown;
  try { parsed = JSON.parse(text); } catch { return null; }
  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) { return null; }
  const field = (name: string): unknown => Object.entries(parsed).find(([k]) => k === name)?.[1];
  const value = field('value');
  const unit = field('unit');
  const status = field('status');
  return {
    value: typeof value === 'number' || typeof value === 'string' || typeof value === 'boolean' ? String(value) : null,
    unit: typeof unit === 'string' && unit !== '' ? unit : null,
    flags: Array.isArray(status) ? status.filter((f): f is string => typeof f === 'string') : [],
    raw: text,
  };
}

function ReadingValue({ reading }: { readonly reading: ReadingView }) {
  const json = sourceJson(reading.value);
  if (json === null) { return <Quantity value={reading.value} unit={reading.unit} />; }
  return (
    <span className="reading-value">
      <Quantity value={json.value} unit={reading.unit ?? json.unit} />
      <details className="reading-raw"><summary>{s.showRaw}</summary><code className="mono">{json.raw}</code></details>
    </span>
  );
}

function ReadingQuality({ reading }: { readonly reading: ReadingView }) {
  const flags = sourceJson(reading.value)?.flags ?? [];
  return (
    <span className="reading-quality">
      {reading.quality ?? (flags.length === 0 ? <span className="help">{s.noQuality}</span> : null)}
      {flags.map((flag) => <StatusBadge key={flag} tone="warn" label={flag.replaceAll('_', ' ')} />)}
    </span>
  );
}

function readingTone(x: ReadingView, now: number, staleAfter: number): Tone {
  if (x.gap !== null) {
    return 'fault';
  }
  return isOld(x.at_ms, now, staleAfter) ? 'warn' : 'none';
}

export function Readings({ source }: { readonly source: string }) {
  const { settings } = useEngine();
  const pages = usePages('readings');
  const [state] = useReadings(source, pages);
  return (
    <Panel title={s.readings}>
      <Show state={state}>
        {(view, at) => {
          if (view.replaying !== null) {
            return <EmptyState text={s.readingsReplaying(view.replaying.read, view.replaying.of)} />;
          }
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

