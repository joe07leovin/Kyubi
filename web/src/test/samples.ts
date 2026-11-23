// Engine answers for screen tests, in the engine's own shapes.
import type { AskSetupView, ConnectionView, PlantView, ReadingView, ReadingsView, SourceView, SourcesView, UnsureTag, UnsureView } from '../api/types';


export const AT = 1_763_400_000_000;
/** The page's clock in tests: four seconds after the samples were read. */
export const NOW = AT + 4_000;

export const profile: ConnectionView = { adapter: 'test-adapter', version: '1.0.0', protocol: 'Test protocol', address: '127.0.0.1', tags: 2, enabled: true, presentation: { icon: ['M3 3.5h10v9H3z'], tags: ['Plant', 'Poll'] } };
export const overview = { command_help: { install: 'Usage: kyubi adapters install', source: 'Usage: kyubi connections template' }, site: { id: 'plant', label: 'Plant', purpose: 'Packaging' }, collector: 'edge', runtimes: 2, needs_naming: 1, named: 1, assets: 1, missing: 1, log_bytes: 1024, capacity_bytes: 1048576, storage_at_ms: AT, outputs: [], outputs_not_shown: 0 };

export const upSource: SourceView = { profile, source: 'press-1', state: 'up', cause: null, down_since_ms: null, last_received_ms: AT, next_try_ms: null, received: 12 };
export const downSource: SourceView = { profile, source: 'press-2', state: 'retrying', cause: 'connection refused', down_since_ms: AT, last_received_ms: null, next_try_ms: AT, received: 0 };

export const sources: SourcesView = { overview, at_ms: AT, sampled_ms: AT, not_shown: 0, sources: [upSource, downSource] };

export const liveReading: ReadingView = { source: 'press-1', address: 'D:100', point: 'press-1 D:100', meaning: 'Plant/Press 1/oil temperature', value: '41', unit: 'degC', quality: 'good', at_ms: AT, gap: null, unconfirmed: false };
export const gapReading: ReadingView = { source: 'press-2', address: 'D:7', point: 'press-2 D:7', meaning: null, value: null, unit: null, quality: null, at_ms: AT, gap: { cause: 'disconnected', last_seen_ms: AT }, unconfirmed: true };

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

export const machine = { node: { measures: 1, id: 'm1', level: 'owner', label: 'Press 1', class: 'press', children: 1 }, place: 'Packaging hall', schema: 'company-schema', kind: 'press', requirements: ['press must have temperature'], sources: ['press-1'], last: null };
export const machines = { view: 'view-1', total: 1, places: 1, page: { items: [machine], next: null } };
export const machineMeasures = { ...measures, machine, node: machine.node, parent: plant.page.items[0] ?? null, page: { next: null, items: measures.page.items.map((item) => ({ ...item, unit: '°C' })) } };

// ---- Rules: sample answers in the shape the Rules screen asks for (the front door does not
// serve rules yet). Simulator names only.
export const ruleList: import('../api/types').RulesView = {
  view: 'rules-1',
  items: [
    { id: 'oil-hot-press-busy', name: 'Oil hot while the press is busy', state: 'firing', since_ms: AT - 360_000, summary: 'oil above 60 °C, press running, no work order', cross_site: false, waiting: true, waiting_for: [] },
    { id: 'oil-hot', name: 'Oil hot on press-1', state: 'running', since_ms: null, summary: 'press-1 oil temperature above 60 °C for 2 min', cross_site: false, waiting: false, waiting_for: [] },
    { id: 'line-b-predicts', name: 'Line B predicts line A', state: 'paused', since_ms: null, summary: 'Cross-site · line B stops, line A ticket after a day', cross_site: true, waiting: false, waiting_for: [] },
  ],
};

export const ruleDetail: import('../api/types').RuleView = {
  view: 'rule-oil-3',
  rule: ruleList.items[0] ?? ruleList.items[1] ?? { id: '', name: '', state: 'running', since_ms: null, summary: '', cross_site: false, waiting: false, waiting_for: [] },
  site: 'Plant',
  origin: 'ask',
  version: 3,
  approved_by: 'engineer',
  asked: { sentence: 'If the oil on press 1 stays over 60 degrees for two minutes while it is pressing and nobody has a work order on it, raise an alarm and open a ticket.', by: 'operator', at_ms: AT - 3 * 86_400_000 },
  when: [{ text: 'press-1 oil temperature is above 60 °C for 2 min', detail: 'press-1 · oil temperature', now: '64 °C · 6 min', state: 'met' }],
  only_if: [
    { text: 'press-1 is running', detail: 'press-1 · running', now: 'running', state: 'met' },
    { text: 'No work order is open for press-1', detail: 'Work orders', now: 'none open', state: 'met' },
  ],
  then: [
    { text: 'Raise an alarm', detail: 'high', now: '17:00', state: 'alarm' },
    { text: 'Open a ticket', detail: 'Maintenance tickets', now: '#4182 · 17:00', state: 'done' },
    { text: 'After 10 min still on, notify the shift lead', detail: 'shift lead on duty', now: 'in 4 min', state: 'waiting' },
  ],
  would_have_fired: null,
  proposed: {
    version: 4,
    asked: 'Only on weekdays, and also watch press-2.',
    before: [
      { change: 'same', text: 'When press-1 oil temperature is above 60 °C for 2 min', detail: null, was: null },
      { change: 'same', text: 'Raise an alarm · open a ticket', detail: null, was: null },
    ],
    after: [
      { change: 'changed', text: 'When press-1 or press-2 oil temperature is above 60 °C for 2 min', detail: 'press-1 · press-2', was: 'press-1' },
      { change: 'added', text: 'Only on weekdays', detail: 'Mon to Fri, site time', was: null },
      { change: 'same', text: 'Raise an alarm · open a ticket', detail: null, was: null },
    ],
  },
  versions: [
    { version: 3, summary: 'Notify the shift lead after 10 min', asked_by: 'operator', approved_by: 'engineer', commit: '4e1a9c2', at_ms: AT - 3 * 86_400_000, running: true, from_git: false, why: 'Tell the shift lead when it lasts 10 min' },
    { version: 2, summary: 'Added: no open work order', asked_by: 'operator', approved_by: 'engineer', commit: 'b77d013', at_ms: AT - 8 * 86_400_000, running: false, from_git: false, why: 'Not while a work order is open' },
  ],
  git: { repo: 'plant-rules', branch: 'main', in_sync: true, at_ms: AT - 60_000 },
  file: { path: 'rules/oil-hot-press-busy.yaml', text: 'rule: oil-hot-press-busy\nversion: 3\nwhen:\n  signal: press-1/oil-temperature\n  above: { value: 60, unit: degC }\n  for: 2m\n' },
  sites: [
    { site: 'Plant', box: 'edge', this_site: true, fits: true, note: 'v3 running', state: 'running' },
    { site: 'Second plant', box: 'edge-2', this_site: false, fits: true, note: 'fits · press-7, press-8', state: 'can be offered' },
    { site: 'Third plant', box: 'edge-3', this_site: false, fits: false, note: 'missing · no oil temperature at this site', state: "can't run yet" },
  ],
};

/** Ask's setup: off (nothing set up yet), and Claude with a stored key. */
export const askOff: AskSetupView = {
  view: 'ab'.repeat(32), provider: 'off', ready: false, reason: 'No Ask provider is set up', key_stored: false,
  owner_steps: [], upload_bytes: 32_768, upload_types: ['text/plain', 'text/csv', 'text/markdown'], upload_per_question: 4,
};
export const askClaude: AskSetupView = { ...askOff, view: 'cd'.repeat(32), provider: 'claude', ready: true, reason: null, key_stored: true };
/** What the learning engine learned (the front door's example plant has the same shape). */
export const learningSample: import('../api/types').LearningView = {
  view: 'learning-1',
  packs: [
    { id: 'drive-behaviour', label: 'Drive behaviour', description: 'Normal range of the drive per operating state.', kind: 'normal-range', inputs: ['frequency', 'current'], state: 'state', target: null,
      ranges: [{ input: 'frequency', state: 0, count: 300, mean: 0, spread: 0, low: 0, high: 0 }, { input: 'frequency', state: 1, count: 1_200, mean: 49.9, spread: 0.2, low: 49.1, high: 50.6 }],
      outside: 3, curve: null, samples: 1_500, versions: [], last_run: null },
    { id: 'pump-curve', label: 'Pump curve', description: 'Flow against speed.', kind: 'relation-curve', inputs: ['speed'], state: null, target: 'flow', ranges: [], outside: 0,
      curve: { a: 1, b: 2, c: 0.02, r2: 0.98, samples: 800, bins: [[10, 23, 100], [30, 79, 100], [50, 151, 100]] }, samples: 800, versions: [], last_run: null },
    { id: 'energy-per-machine', label: 'Energy per machine', description: 'Power from speed and load.', kind: 'linear', inputs: ['speed', 'load'], state: null, target: 'power', ranges: [], outside: 0, curve: null, samples: 5_000,
      versions: [
        { id: 'energy-per-machine-v2-aa', version: 2, parameters: 3, held_out_fit: 0.97, held_out_loss: 0.03, held_out: 1_000, from_ms: AT - 1_000_000, to_ms: AT, decision: null },
        { id: 'energy-per-machine-v1-bb', version: 1, parameters: 3, held_out_fit: 0.95, held_out_loss: 0.05, held_out: 1_000, from_ms: AT - 2_000_000, to_ms: AT - 1_000_000, decision: { approved: true, by: 'j.engineer', at_ms: AT - 500_000 } },
      ],
      last_run: { started_ms: AT - 400, finished_ms: AT, samples: 5_000, epochs: 200, first_loss: 1, last_loss: 0.03 } },
  ],
};

/** v2 and v3 of the EXAMPLE rule compared, as the rule book answers. */
export const ruleCompare: import('../api/types').RuleCompareView = {
  id: 'oil-hot-press-busy', from: 2, to: 3,
  changes: [{ change: 'added', text: 'notify the shift lead after 10 min', detail: null, was: null }],
  lines: [
    { change: 'same', text: 'rule: oil-hot-press-busy' },
    { change: 'removed', text: 'version: 2' },
    { change: 'added', text: 'version: 3' },
    { change: 'same', text: 'when:' },
    { change: 'same', text: '  signal: press-1/oil-temperature' },
    { change: 'same', text: '  above: { value: 60, unit: degC }' },
    { change: 'same', text: '  for: 2m' },
    { change: 'added', text: 'do:' },
    { change: 'added', text: '  - { after: 10m, notify: role/shift-lead }' },
  ],
  fired: { days: 7, from: [AT - 6 * 86_400_000, AT - 4 * 86_400_000, AT - 86_400_000], to: [AT - 4 * 86_400_000, AT - 86_400_000] },
};
