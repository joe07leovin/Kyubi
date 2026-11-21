// The trend chart's arithmetic, kept apart from drawing so it is tested on its own: panels by
// unit, value and time ticks, and the bucket under the pointer. No chart library.
import type { TrendBucket, TrendView } from '../../src/api/types';
import type { SignalLabel } from '../../src/visualisers/contract';

export interface Line {
  readonly label: string;
  readonly unit: string | null;
  /** Index into the categorical chart tokens --cat-1..7. */
  readonly colour: number;
  readonly width_ms: number;
  readonly buckets: readonly TrendBucket[];
}

/** One panel per unit: values with different units never share an axis or a scale. */
export interface Panel {
  readonly unit: string | null;
  readonly lines: readonly Line[];
}

const CATEGORIES = 7;

export function panels(view: TrendView, labels: readonly SignalLabel[]): Panel[] {
  const byUnit = new Map<string, Line[]>();
  view.series.forEach((series, index) => {
    const label = labels.find((l) => l.source === series.signal.source && l.address === series.signal.address);
    const unit = label?.unit ?? null;
    const line: Line = { label: label?.label ?? `${series.signal.source} ${series.signal.address}`, unit, colour: index % CATEGORIES, width_ms: series.width_ms, buckets: series.buckets };
    const key = unit ?? '';
    byUnit.set(key, [...(byUnit.get(key) ?? []), line]);
  });
  return [...byUnit.values()].map((lines) => ({ unit: lines[0]?.unit ?? null, lines }));
}

/** Lowest and highest value a panel shows: the band when shown, else the averages. */
export function extent(panel: Panel, band: boolean): readonly [number, number] | null {
  let lo = Infinity;
  let hi = -Infinity;
  for (const line of panel.lines) {
    for (const [, min, max, avg] of line.buckets) {
      lo = Math.min(lo, band ? min : avg);
      hi = Math.max(hi, band ? max : avg);
    }
  }
  if (!Number.isFinite(lo) || !Number.isFinite(hi)) { return null; }
  if (lo === hi) { return [lo - 1, hi + 1]; }
  return [lo, hi];
}

const TEN = 10;
const TWO = 2;
const FIVE = 5;
/** Tolerance for the last tick, and the digits a tick keeps, against binary rounding. */
const EPSILON = 1e-9;
const DIGITS = 12;

/** About `count` round values covering [lo, hi]: steps of 1, 2 or 5 times a power of ten. */
export function valueTicks(lo: number, hi: number, count: number): number[] {
  const raw = (hi - lo) / Math.max(1, count);
  const power = TEN ** Math.floor(Math.log10(raw));
  const step = [1, TWO, FIVE, TEN].map((m) => m * power).find((s) => s >= raw) ?? raw;
  const ticks: number[] = [];
  for (let v = Math.ceil(lo / step) * step; v <= hi + step * EPSILON; v += step) { ticks.push(Number(v.toPrecision(DIGITS))); }
  return ticks;
}

const MINUTE = 60_000;
const DAY = 86_400_000;
/** Round time steps: 1, 5, 15 and 30 minutes; 1, 2, 3, 6 and 12 hours; 1, 2 and 7 days. */
const FIVE_MINUTES = 300_000;
const QUARTER_HOUR = 900_000;
const HALF_HOUR = 1_800_000;
const HOUR = 3_600_000;
const TWO_HOURS = 7_200_000;
const THREE_HOURS = 10_800_000;
const SIX_HOURS = 21_600_000;
const HALF_DAY = 43_200_000;
const TWO_DAY_STEP = 172_800_000;
const WEEK = 604_800_000;
const STEPS = [MINUTE, FIVE_MINUTES, QUARTER_HOUR, HALF_HOUR, HOUR, TWO_HOURS, THREE_HOURS, SIX_HOURS, HALF_DAY, DAY, TWO_DAY_STEP, WEEK];

/** About `count` round times in [from, to). */
export function timeTicks(from: number, to: number, count: number): number[] {
  const step = STEPS.find((s) => (to - from) / s <= count) ?? (STEPS.at(-1) ?? MINUTE);
  const ticks: number[] = [];
  for (let t = Math.ceil(from / step) * step; t < to; t += step) { ticks.push(t); }
  return ticks;
}

/** The bucket nearest to time `at`, by binary search: O(log n) per pointer move. */
export function nearest(buckets: readonly TrendBucket[], at: number): TrendBucket | null {
  if (buckets.length === 0) { return null; }
  let lo = 0;
  let hi = buckets.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if ((buckets[mid]?.[0] ?? 0) < at) { lo = mid + 1; } else { hi = mid; }
  }
  const after = buckets[lo];
  const before = buckets[Math.max(0, lo - 1)];
  if (after === undefined || before === undefined) { return after ?? before ?? null; }
  return Math.abs(before[0] - at) <= Math.abs(after[0] - at) ? before : after;
}

/** A value for people: up to four significant figures, the unit beside it. */
const WHOLE_FROM = 10_000;
const FIGURES = 4;
const TWO_DAYS = 172_800_000;
const TIME_DIGITS = 2;

export function value(v: number, unit: string | null): string {
  const shown = Math.abs(v) >= WHOLE_FROM || v === Math.trunc(v) ? Math.round(v).toLocaleString('en-GB') : Number(v.toPrecision(FIGURES)).toLocaleString('en-GB');
  return unit === null ? shown : `${shown} ${unit}`;
}

/** A tick time: hours and minutes within two days, else day and month (UTC, as the log). */
export function time(at: number, span: number): string {
  const d = new Date(at);
  const hm = `${String(d.getUTCHours()).padStart(TIME_DIGITS, '0')}:${String(d.getUTCMinutes()).padStart(TIME_DIGITS, '0')}`;
  return span <= TWO_DAYS ? hm : `${String(d.getUTCDate())} ${d.toLocaleString('en-GB', { month: 'short', timeZone: 'UTC' })}`;
}
