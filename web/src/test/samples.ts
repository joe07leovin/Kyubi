// Engine answers for screen tests, in the engine's own shapes.
import type { PlantView, ReadingView, ReadingsView, SourceView, SourcesView, UnsureTag, UnsureView } from '../api/types';


export const AT = 1_763_400_000_000;
/** The page's clock in tests: four seconds after the samples were read. */
export const NOW = AT + 4_000;

export const upSource: SourceView = { source: 'press-1', state: 'up', cause: null, down_since_ms: null, last_received_ms: AT, next_try_ms: null, received: 12 };
export const downSource: SourceView = { source: 'press-2', state: 'retrying', cause: 'connection refused', down_since_ms: AT, last_received_ms: null, next_try_ms: AT, received: 0 };

export const sources: SourcesView = { at_ms: AT, sampled_ms: AT, not_shown: 0, sources: [upSource, downSource] };

export const liveReading: ReadingView = { point: 'press-1 D:100', meaning: 'Plant/Press 1/oil temperature', value: '41', unit: 'degC', quality: 'good', at_ms: AT, gap: null };
export const gapReading: ReadingView = { point: 'press-2 D:7', meaning: null, value: null, unit: null, quality: null, at_ms: AT, gap: { cause: 'disconnected', last_seen_ms: AT } };

export const readings: ReadingsView = {
  total: 2,
  not_tracked: 0,
  page: {
    next: null,
    items: [liveReading, gapReading],
  },
};

export const tag = (name: string, extra: Partial<UnsureTag> = {}): UnsureTag => ({
  tag: { device: 'press-1', address: name },
  cohort: { device: 'press-1', address: name },
  name,
  guess: [{ column: 'Machine', value: 'Press 1' }],
  confidence: 'Medium',
  reason: 'name contains a known machine word',
  look_alikes: 0,
  problems: [],
  ...extra,
});

export const unsure = (tags: UnsureTag[]): UnsureView => ({
  view: 'view-1',
  columns: [{ column: 'equipment', header: 'Machine' }],
  total: tags.length,
  page: { items: tags, next: null },
});

export const plant: PlantView = {
  view: 'view-1',
  unmapped: { declined: 1, not_sure: 2, not_in_mapping: 3 },
  page: { next: null, items: [{ id: 'n1', level: 'site', label: 'Plant', class: null, children: 0 }] },
};

/** `n` unsure tags served a page at a time by cursor, as the engine pages them. */
export function manyUnsure(n: number) {
  const all = Array.from({ length: n }, (_, i) => tag(`TT${String(i).padStart(4, '0')}`, { look_alikes: n - 1, cohort: { device: 'press-1', address: 'TT0000' } }));
  return (body: Record<string, unknown>) => {
    const from = typeof body.after === 'string' ? Number(body.after) : 0;
    const limit = typeof body.limit === 'number' ? body.limit : 0;
    const items = all.slice(from, from + limit);
    const next = from + limit < n ? String(from + limit) : null;
    return { status: 200, body: { ...unsure([]), total: n, page: { items, next } } };
  };
}
