import { describe, expect, it } from 'vitest';
import type { PageRequest, ReadingView, ReadingsView, TrendView } from '../api/types';
import type { SignalLabel } from './contract';
import { load, type SlotReads, type View } from './Slot';

const reading = (source: string, address: string): ReadingView => ({ source, address, point: address, meaning: null, value: '1', unit: null, quality: null, at_ms: 0, gap: null, unconfirmed: false, parts: [] });
const signal = (source: string, address: string): SignalLabel => ({ source, address, label: address, unit: null });
const latestOf = (signals: readonly SignalLabel[]): View => ({ signals, from_ms: 0, to_ms: 0, points: 0 });

/** A plant whose sources have many points, served a page at a time, ordered by point. */
function plant(points: Readonly<Record<string, readonly string[]>>) {
  const asked: { readonly source: string | null; readonly after: string | null }[] = [];
  const client: SlotReads = {
    readings: (page: PageRequest, ...rest: readonly [AbortSignal | null, string | null]): Promise<ReadingsView> => {
      const source = rest[1];
      asked.push({ source, after: page.after });
      const all = points[source ?? ''] ?? [];
      const start = page.after === null ? 0 : Number(page.after);
      const items = all.slice(start, start + page.limit).map((address) => reading(source ?? '', address));
      const next = start + page.limit < all.length ? String(start + page.limit) : null;
      return Promise.resolve({ total: all.length, not_tracked: 0, replaying: null, page: { items, next } });
    },
    trend: (): Promise<TrendView> => Promise.resolve({ series: [] }),
  };
  return { client, asked };
}

describe('Slot data', () => {
  it('reads the latest of each signal per source, page by page, however many other points there are', async () => {
    const many = Array.from({ length: 500 }, (_, i) => `D:${String(i).padStart(3, '0')}`);
    const { client, asked } = plant({ press: many, oven: ['T1', 'T2'] });
    const data = await load(client, 'latest_table', latestOf([signal('press', 'D:420'), signal('oven', 'T2')]), new AbortController().signal, 100);
    expect(data).toEqual({ items: [reading('press', 'D:420'), reading('oven', 'T2')] });
    // press: pages until D:420 is found (5 of them), never one site-wide page; oven: one page.
    expect(asked.filter((a) => a.source === 'press')).toHaveLength(5);
    expect(asked.every((a) => a.source !== null)).toBe(true);
  });

  it('stops at the end of a source whose signal is not there', async () => {
    const { client, asked } = plant({ press: ['D:1', 'D:2', 'D:3'] });
    const data = await load(client, 'latest_table', latestOf([signal('press', 'D:9')]), new AbortController().signal, 2);
    expect(data).toEqual({ items: [] });
    expect(asked).toHaveLength(2);
  });
});
