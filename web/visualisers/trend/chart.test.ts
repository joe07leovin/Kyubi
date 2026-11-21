import { describe, expect, it } from 'vitest';
import { extent, nearest, panels, time, timeTicks, value, valueTicks } from './chart';
import type { TrendView } from '../../src/api/types';

const view: TrendView = { series: [
  { signal: { source: 'p', address: 'speed' }, width_ms: 60_000, buckets: [[0, 1, 9, 5, 6, 3], [60_000, 2, 4, 3, 3, 2]] },
  { signal: { source: 'p', address: 'flow' }, width_ms: 60_000, buckets: [[0, 300, 310, 305, 306, 2]] },
  { signal: { source: 'p', address: 'speed2' }, width_ms: 60_000, buckets: [] },
] };
const labels = [
  { source: 'p', address: 'speed', label: 'Speed', unit: 'rpm' },
  { source: 'p', address: 'flow', label: 'Flow', unit: 'm³/h' },
  { source: 'p', address: 'speed2', label: 'Speed 2', unit: 'rpm' },
];

describe('the trend chart', () => {
  it('gives each unit its own panel and scale, never a shared axis', () => {
    const shown = panels(view, labels);
    expect(shown.map((p) => [p.unit, p.lines.map((l) => l.label)])).toEqual([['rpm', ['Speed', 'Speed 2']], ['m³/h', ['Flow']]]);
    expect(extent(shown[0] ?? { unit: null, lines: [] }, true)).toEqual([1, 9]);
    expect(extent(shown[0] ?? { unit: null, lines: [] }, false)).toEqual([3, 5]);
    expect(extent({ unit: null, lines: [] }, true)).toBeNull();
  });
  it('puts round ticks inside the range', () => {
    expect(valueTicks(0, 10, 4)).toEqual([0, 5, 10]);
    expect(valueTicks(1.3, 1.7, 4)).toEqual([1.3, 1.4, 1.5, 1.6, 1.7]);
    const hours = timeTicks(0, 8 * 3_600_000, 6);
    expect(hours[1]).toBe(2 * 3_600_000);
    expect(hours.every((t) => t < 8 * 3_600_000)).toBe(true);
  });
  it('finds the bucket under the pointer by binary search', () => {
    const buckets = Array.from({ length: 1000 }, (_, i) => [i * 60_000, 0, 0, i, i, 1] as const);
    expect(nearest(buckets, 500 * 60_000 + 29_000)?.[3]).toBe(500);
    expect(nearest(buckets, 500 * 60_000 + 31_000)?.[3]).toBe(501);
    expect(nearest([], 5)).toBeNull();
  });
  it('writes values and times for people', () => {
    expect(value(1482.3, 'rpm')).toBe('1,482 rpm');
    expect(value(7.234, null)).toBe('7.234');
    expect(time(Date.UTC(2026, 10, 21, 9, 5), 3_600_000)).toBe('09:05');
    expect(time(Date.UTC(2026, 10, 21, 9, 5), 30 * 86_400_000)).toBe('21 Nov');
  });
});
