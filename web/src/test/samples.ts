// Engine answers for screen tests, in the engine's own shapes.
import type { PlantView, ReadingView, ReadingsView, SourceView, SourcesView, UnsureTag, UnsureView } from '../api/types';


export const AT = 1_763_400_000_000;
/** The page's clock in tests: four seconds after the samples were read. */
export const NOW = AT + 4_000;

export const profile = { adapter: 'test-adapter', version: '1.0.0', protocol: 'Test protocol', address: '127.0.0.1', tags: 2, enabled: true };
export const overview = { command_help: { install: 'Usage: kyubi adapters install', source: 'Usage: kyubi connections template' }, site: { id: 'plant', label: 'Plant', purpose: 'Packaging' }, collector: 'edge', runtimes: 2, needs_naming: 1, named: 1, assets: 1, missing: 1, log_bytes: 1024, capacity_bytes: 1048576, storage_at_ms: AT, outputs: [], outputs_not_shown: 0 };

export const upSource: SourceView = { profile, source: 'press-1', state: 'up', cause: null, down_since_ms: null, last_received_ms: AT, next_try_ms: null, received: 12 };
export const downSource: SourceView = { profile, source: 'press-2', state: 'retrying', cause: 'connection refused', down_since_ms: AT, last_received_ms: null, next_try_ms: AT, received: 0 };

export const sources: SourcesView = { overview, at_ms: AT, sampled_ms: AT, not_shown: 0, sources: [upSource, downSource] };

export const liveReading: ReadingView = { source: 'press-1', point: 'press-1 D:100', meaning: 'Plant/Press 1/oil temperature', value: '41', unit: 'degC', quality: 'good', at_ms: AT, gap: null, unconfirmed: false };
export const gapReading: ReadingView = { source: 'press-2', point: 'press-2 D:7', meaning: null, value: null, unit: null, quality: null, at_ms: AT, gap: { cause: 'disconnected', last_seen_ms: AT }, unconfirmed: true };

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
  state: 'proposed',
  machine: '',
  proposed: '',
  unknown: '',
  ask: '',
  questions: [],
  shifted_at_ms: null,
  ...extra,
});

export const unsure = (tags: UnsureTag[], extra: Partial<UnsureView> = {}): UnsureView => ({
  view: 'view-1',
  columns: [{ column: 'equipment', header: 'Machine' }],
  evidence: [],
  total: tags.length,
  page: { items: tags, next: null },
  ...extra,
});

export const plant: PlantView = {
  view: 'view-1',
  unmapped: { declined: 1, not_sure: 2, not_in_mapping: 3 },
  page: { next: null, items: [{ measures: 1, id: 'n1', level: 'site', label: 'Plant', class: null, children: 0 }] },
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

export const scopedReadings = (body: Record<string, unknown>) => {
  const items = readings.page.items.filter((item) => body.source === null || item.source === body.source);
  return { status: 200, body: { ...readings, total: items.length, page: { items, next: null } } };
};
export const measures = { machine: null, view: 'view-1', node: plant.page.items[0], parent: null, total: 1, page: { next: null, items: [{ tag: { device: 'press-1', address: 'D:100' }, measure: 'oil temperature', kind: 'reading', unit: 'degC', reading: liveReading }] } };

export const machine = { node: { measures: 1, id: 'm1', level: 'owner', label: 'Press 1', class: 'press', children: 1 }, place: 'Packaging hall', schema: 'company-schema', kind: 'press', requirements: ['press must have temperature'] };
export const machines = { view: 'view-1', total: 1, places: 1, page: { items: [machine], next: null } };
export const machineMeasures = { ...measures, machine, node: machine.node, parent: plant.page.items[0] ?? null, page: { next: null, items: measures.page.items.map((item) => ({ ...item, unit: '°C' })) } };
