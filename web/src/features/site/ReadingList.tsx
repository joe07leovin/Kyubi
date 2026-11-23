// Site › In › Latest readings (owner-approved docs/designs/site-readings.html): grouped by the
// origin path (the leading parts of the source's own names, split where the engine says they
// split), one row per signal: equipment, signal, value with unit, the last 10 minutes as a
// sparkline, quality as a tint, time. Search; By device / Flat. Rows never wrap; only the rows on
// screen are drawn, so a source with hundreds of signals stays light.
import { useMemo, useState, type UIEvent } from 'react';
import { usePoll, useEngine } from '../../app/engine';
import { Show } from '../../app/Polled';
import { useUrlState } from '../../app/url';
import type { ReadingView, ReadingsView, TrendView } from '../../api/types';
import { isOld } from '../../components/Age';
import { EmptyState } from '../../components/EmptyState';
import { Quantity } from '../../components/Quantity';
import { tone } from '../../components/State';
import { Truncate } from '../../components/Truncate';
import { en } from '../../strings/en';
import { sourceJson } from './Readings';

const s = en.sources;
/** Signals of one source this list holds at most (pages read in turn until then). */
const HELD = 2000;
/** The sparkline's window. */
const SPARK_MS = 600_000;
/** Buckets in a sparkline. */
const SPARK_POINTS = 30;
/** Signals one trend question carries (the read side's own bound, config/trend.toml). */
const PER_QUERY = 8;
/** Drawn heights, px, as the tokens set them (--row and the group header). */
const ROW_PX = 36;
const HEAD_PX = 44;
/** Rows drawn above and below the visible ones. */
const OVERSCAN = 8;
/** Height of the list's window before it scrolls, px (about 16 rows). */
const WINDOW_PX = 600;
const MINUTE = 60_000;
/** From the end of a name's parts: the signal is the last, the equipment the one before; a
 * name with fewer parts than PATH_FROM has no group path of its own. */
const EQUIPMENT_AT = -2;
const PATH_FROM = 3;
/** The sparkline's drawing box (viewBox units): width, height and its top and bottom room. */
const SPARK_W = 100;
const SPARK_H = 20;
const SPARK_PAD = 2;
/** A sparkline needs two values to draw a line. */
const SPARK_MIN = 2;

/** Puts a drawn item at `px` from the top of the list's space (the windowing's position is
 * data, set as a CSS variable the stylesheet reads). */
const place = (px: number) => (el: HTMLElement | null) => { el?.style.setProperty('--at', `${String(px)}px`); };

export interface Row {
  readonly reading: ReadingView;
  readonly group: string;
  readonly path: readonly string[];
  readonly equipment: string;
  readonly signal: string;
}

/** Where a reading sits: the leading parts are its group, the last two its equipment and
 * signal. A name of one or two parts has no group path of its own. */
export function placed(reading: ReadingView): Row {
  const parts = reading.parts.length > 0 ? reading.parts : [reading.point];
  const signal = parts.at(-1) ?? reading.point;
  const equipment = parts.length >= -EQUIPMENT_AT ? (parts.at(EQUIPMENT_AT) ?? '') : '';
  const path = parts.length >= PATH_FROM ? parts.slice(0, EQUIPMENT_AT) : [];
  return { reading, group: path.join(' › '), path, equipment, signal };
}

type Quality = 'good' | 'stale' | 'bad';
function qualityOf(r: ReadingView, now: number, staleAfter: number): Quality {
  if (r.gap !== null) { return 'bad'; }
  const word = (r.quality ?? 'good').toLowerCase();
  if (word !== 'good' && word !== 'ok') { return 'bad'; }
  return isOld(r.at_ms, now, staleAfter) ? 'stale' : 'good';
}

/** Every reading of `source`, page after page, up to HELD. */
function useAll(source: string) {
  const { settings } = useEngine();
  return usePoll(async (client, signal) => {
    const items: ReadingView[] = [];
    let after: string | null = null;
    let last: ReadingsView | null = null;
    do {
      last = await client.readings({ after, limit: settings.page_items }, signal, source);
      items.push(...last.page.items);
      after = last.page.next;
    } while (after !== null && items.length < HELD);
    return { items, total: last.total, notTracked: last.not_tracked };
  }, `readings-all:${source}`);
}

export function ReadingList({ source }: { readonly source: string }) {
  const [state] = useAll(source);
  const [mode, setMode] = useUrlState('readings', 'device');
  const [find, setFind] = useState('');
  return (
    <section className="plate readings" aria-labelledby="readings-title">
      <Show state={state}>
        {(all, at) => <Body all={all.items} total={all.total} notTracked={all.notTracked} at={at} mode={mode === 'flat' ? 'flat' : 'device'} setMode={setMode} find={find} setFind={setFind} />}
      </Show>
    </section>
  );
}

function Body({ all, total, notTracked, at, mode, setMode, find, setFind }: {
  readonly all: readonly ReadingView[]; readonly total: number; readonly notTracked: number; readonly at: number;
  readonly mode: 'device' | 'flat'; readonly setMode: (m: string) => void;
  readonly find: string; readonly setFind: (f: string) => void;
}) {
  const { settings } = useEngine();
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());
  const [top, setTop] = useState(0);
  const word = find.trim().toLowerCase();
  const rows = useMemo(() => all.map(placed).filter((r) => word === '' || r.reading.point.toLowerCase().includes(word) || (r.reading.meaning ?? '').toLowerCase().includes(word)), [all, word]);
  // The drawn list: group headers and rows, each with its height.
  const items = useMemo(() => {
    if (mode === 'flat') { return rows.map((row) => ({ kind: 'row' as const, row, key: row.reading.point })); }
    const groups = new Map<string, Row[]>();
    for (const row of rows) { groups.set(row.group, [...(groups.get(row.group) ?? []), row]); }
    return [...groups.entries()].flatMap(([group, members]) => [
      { kind: 'head' as const, group, members, key: `head:${group}` },
      ...(closed.has(group) ? [] : members.map((row) => ({ kind: 'row' as const, row, key: row.reading.point }))),
    ]);
  }, [rows, mode, closed]);
  // Where each drawn item starts: the running sum of the heights before it.
  const offsets = useMemo(() => items.map((item) => (item.kind === 'head' ? HEAD_PX : ROW_PX)).reduce<{ readonly starts: number[]; readonly y: number }>((sum, h) => {
    sum.starts.push(sum.y);
    return { starts: sum.starts, y: sum.y + h };
  }, { starts: [], y: 0 }).starts, [items]);
  const height = items.length === 0 ? 0 : (offsets.at(-1) ?? 0) + (items.at(-1)?.kind === 'head' ? HEAD_PX : ROW_PX);
  const first = Math.max(0, offsets.findIndex((y) => y + ROW_PX >= top) - OVERSCAN);
  const lastVisible = offsets.findIndex((y) => y > top + WINDOW_PX);
  const end = Math.min(items.length, (lastVisible === -1 ? items.length : lastVisible) + OVERSCAN);
  const shown = items.slice(first, end);
  const visibleRows = shown.flatMap((item) => (item.kind === 'row' ? [item.row] : []));
  const sparks = useSparks(visibleRows);
  const onScroll = (event: UIEvent<HTMLDivElement>) => { setTop(event.currentTarget.scrollTop); };
  const toggle = (group: string) => { const next = new Set(closed); if (next.has(group)) { next.delete(group); } else { next.add(group); } setClosed(next); };
  return <>
    <div className="readings-head">
      <h3 id="readings-title" className="plate-title">{s.latest(total)}</h3>
      <span className="readings-tools">
        <input className="input" type="search" aria-label={s.searchReadings} placeholder={s.search} value={find} onChange={(e) => { setFind(e.target.value); }} />
        <span className="seg" role="group" aria-label={s.grouping}>
          <button type="button" aria-pressed={mode === 'device'} onClick={() => { setMode('device'); }}>{s.byDevice}</button>
          <button type="button" aria-pressed={mode === 'flat'} onClick={() => { setMode('flat'); }}>{s.flat}</button>
        </span>
      </span>
    </div>
    {rows.length === 0 ? <EmptyState text={all.length === 0 ? s.readingsEmpty : s.noneFound} /> : (
      <div className="readings-window" role="table" aria-label={s.readings} aria-rowcount={rows.length} onScroll={onScroll}>
        <div className={`readings-cols readings-${mode}`} role="row">
          {mode === 'device' ? <span role="columnheader">{s.cols.equipment}</span> : null}
          <span role="columnheader">{mode === 'device' ? s.cols.signal : s.cols.name}</span>
          <span role="columnheader" className="end">{s.cols.value}</span>
          <span role="columnheader">{s.cols.spark}</span>
          <span role="columnheader">{s.cols.quality}</span>
          <span role="columnheader" className="end">{s.cols.at}</span>
        </div>
        <div className="readings-space" ref={(el) => { el?.style.setProperty('--height', `${String(height)}px`); }}>
          {shown.map((item, index) => {
            const y = offsets[first + index] ?? 0;
            if (item.kind === 'head') {
              const stale = item.members.filter((m) => qualityOf(m.reading, at, settings.stale_after_ms) !== 'good').length;
              const open = !closed.has(item.group);
              return (
                <div key={item.key} role="row" className="readings-group" ref={place(y)}>
                  <button type="button" aria-expanded={open} onClick={() => { toggle(item.group); }}>
                    <span aria-hidden="true">{open ? '▾' : '▸'}</span>
                    <Truncate text={item.group === '' ? s.noPath : item.group} />
                  </button>
                  <span className="help">{s.groupLine(item.members.length, stale)}</span>
                </div>
              );
            }
            const r = item.row.reading;
            const q = qualityOf(r, at, settings.stale_after_ms);
            const json = sourceJson(r.value);
            return (
              <div key={item.key} role="row" className={`readings-row readings-${mode}`} ref={place(y)}>
                {mode === 'device' ? <span role="cell"><Truncate text={item.row.equipment} /></span> : null}
                <span role="cell"><Truncate text={mode === 'device' ? item.row.signal : r.point} mono={mode === 'flat'} /></span>
                <span role="cell" className="end">{r.gap === null ? <Quantity value={json?.value ?? r.value} unit={r.unit ?? json?.unit ?? null} /> : null}</span>
                <span role="cell"><Spark buckets={r.source === null || r.address === null ? undefined : sparks.get(`${r.source}\u0000${r.address}`)} /></span>
                <span role="cell"><span className="quality-chip" {...tone(q === 'good' ? 'ok' : q === 'stale' ? 'warn' : 'fault')}>{q === 'stale' ? s.staleFor(Math.round((at - (r.at_ms ?? at)) / MINUTE)) : s.quality[q]}</span></span>
                <span role="cell" className="end figure">{r.at_ms === null ? null : en.clock(r.at_ms)}</span>
              </div>
            );
          })}
        </div>
      </div>
    )}
    {notTracked > 0 ? <p className="help">{s.notTracked(notTracked)}</p> : null}
  </>;
}

/** The last 10 minutes of the rows on screen, PER_QUERY signals a question. */
function useSparks(rows: readonly Row[]): ReadonlyMap<string, readonly number[]> {
  const { now } = useEngine();
  const signals = rows.flatMap((row) => (row.reading.source === null || row.reading.address === null ? [] : [{ source: row.reading.source, address: row.reading.address }]));
  const key = signals.map((x) => `${x.source}\u0000${x.address}`).join('\u0001');
  const to = Math.ceil(now() / MINUTE) * MINUTE;
  const [state] = usePoll(async (client, signal) => {
    const answers: TrendView[] = [];
    for (let at = 0; at < signals.length; at += PER_QUERY) {
      answers.push(await client.trend({ signals: signals.slice(at, at + PER_QUERY), from_ms: to - SPARK_MS, to_ms: to, points: SPARK_POINTS }, signal).catch(() => ({ series: [] })));
    }
    return answers;
  }, `sparks:${key}:${String(to)}`, signals.length > 0);
  return useMemo(() => new Map((state.kind === 'ready' ? state.data : []).flatMap((a) => a.series.map((x) => [`${x.signal.source}\u0000${x.signal.address}`, x.buckets.map((b) => b[3])] as const))), [state]);
}

/** A sparkline: ink only, no axes; nothing drawn when there are no values yet. */
function Spark({ buckets }: { readonly buckets: readonly number[] | undefined }) {
  if (buckets === undefined || buckets.length < SPARK_MIN) { return <span className="help" aria-label={s.noSpark}>{s.noSparkMark}</span>; }
  const low = Math.min(...buckets);
  const high = Math.max(...buckets);
  const span = high - low || 1;
  const step = SPARK_W / (buckets.length - 1);
  const room = SPARK_H - SPARK_PAD * SPARK_MIN;
  const points = buckets.map((v, i) => `${(i * step).toFixed(1)},${(SPARK_H - SPARK_PAD - ((v - low) / span) * room).toFixed(1)}`).join(' ');
  return <svg className="spark" viewBox={`0 0 ${String(SPARK_W)} ${String(SPARK_H)}`} preserveAspectRatio="none" role="img" aria-label={s.sparkLabel(low, high)}><polyline points={points} /></svg>;
}
