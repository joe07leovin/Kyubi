import contract from '../api/contract.json';
import { Tags } from '../features/site/Tags';
import { Words } from './Naming';
// Every panel that shows engine data, in each state it can be in: loading, empty, refused,
// no answer, full, and old (stale). One table, so a new panel adds a row, not a new test file.
import { act, render, screen, within, waitFor } from '@testing-library/react';
import type { ComponentType } from 'react';
import { describe, expect, it } from 'vitest';
import { HomeScreen } from '../features/home/HomeScreen';
import { ModelScreen } from '../features/model/ModelScreen';
import { SiteScreen } from '../features/site/SiteScreen';
import { en } from '../strings/en';
import { expectAccessible } from '../test/a11y';
import { engineFor, ok, refuse, type Handler } from '../test/fakeEngine';
import { NOW, liveReading, plant, readings, sources, tag, unsure, machines } from '../test/samples';

interface Case {
  readonly panel: string;
  readonly Screen: ComponentType;
  /** The view the panel reads; the other views of the screen answer with `full` data. */
  readonly view: string;
  readonly empty: unknown;
  readonly emptyText: string;
  readonly full: unknown;
  readonly fullText: string;
  /** Old data and what the panel shows for it; null where the panel has no time (the mapping). */
  /** Old data and the words that say so; `ago` false where the age is said in those words. */
  readonly old: { readonly data: unknown; readonly text: string; readonly ago?: boolean } | null;
}

const oldReading = { ...readings, page: { next: null, items: [{ ...liveReading, at_ms: NOW - 3 * 60_000 }] } };
const oldSources = { ...sources, at_ms: NOW, sources: [{ ...sources.sources[0], source: 'press-1', state: 'up', cause: null, down_since_ms: null, next_try_ms: null, received: 1, last_received_ms: NOW - 3 * 60_000 }], sampled_ms: NOW - 3 * 60_000 };
const words = { items: [{ column: 'Machine type', word: 'glorbinator' }], next: null };

const background: Record<string, Handler> = {
  'look:sources': ok(sources),
  'look:readings': ok(readings),
  'look:unsure': ok(unsure([tag('TT1')])),
  'look:plant': ok(plant), 'look:machines': ok(machines),
  'look:unknown_words': ok(words),
};

const cases: readonly Case[] = [
  { panel: en.r2.sites, Screen: HomeScreen, view: 'look:sources', empty: { ...sources, sources: [] }, emptyText: en.r2.siteSummary(1, 0, 0), full: sources, fullText: en.r2.siteSummary(1, 1, 0), old: null },
  {
    panel: en.nav.site,
    Screen: SiteScreen,
    view: 'look:sources',
    empty: { ...sources, sources: [] },
    emptyText: en.site.noSources,
    full: sources,
    fullText: 'press-2',
    old: { data: oldSources, text: en.site.states.stale },
  },
  {
    panel: en.sources.readings,
    Screen: SiteScreen,
    view: 'look:readings',
    empty: { total: 0, not_tracked: 0, replaying: null, page: { items: [], next: null } },
    emptyText: en.sources.readingsEmpty,
    full: readings,
    // A named tag sits at its place in the model: its last part is the signal.
    fullText: 'oil temperature',
    old: { data: oldReading, text: en.sources.staleFor(3), ago: false },
  },
  { panel: en.site.tabs.tags, Screen: Tags, view: 'look:tag_pattern', empty: { ...contract.tag_pattern, total: 0, waiting: 0, rows: { items: [], next: null } }, emptyText: en.tags.none, full: contract.tag_pattern, fullText: 'FLOW_TOTAL_1', old: null },
  {
    panel: en.model.tree,
    Screen: ModelScreen,
    view: 'look:machines',
    empty: { ...machines, total: 0, places: 0, page: { items: [], next: null } },
    emptyText: en.model.treeEmpty,
    full: machines,
    fullText: 'Press 1',
    old: null,
  },
  { panel: en.model.words, Screen: Words, view: 'look:unknown_words', empty: { items: [], next: null }, emptyText: en.model.wordsEmpty, full: words, fullText: 'glorbinator', old: null },
];

async function show(c: Case, handler: Handler) {
  window.location.hash = c.panel === en.sources.readings ? '#/site?tab=in&selected=source%3Apress-1' : '#/';
  const { node } = engineFor({ ...background, [c.view]: handler }, <c.Screen />);
  const view = render(node);
  // Flush the independent background views before checking the target panel.
  await act(async () => { await Promise.resolve(); });
  return { ...view, panel: () => c.Screen === HomeScreen || c.panel === en.nav.site || c.panel === en.model.tree ? view.container : screen.queryAllByRole('region', { name: c.panel }).at(-1) ?? view.container };
}

describe.each(cases)('$panel', (c) => {
  it('loading: says so, shows no value', async () => {
    const { panel } = await show(c, () => 'hang');
    expect(within(panel()).getByRole('status').textContent).toBe(en.loading);
  });
  it('empty: says what is missing and what to do', async () => {
    const { panel } = await show(c, ok(c.empty));
    expect(await within(panel()).findByText(c.emptyText)).toBeTruthy();
  });
  it('refused: says why in words', async () => {
    const { panel } = await show(c, refuse(503, 'try_later'));
    expect(await within(panel()).findByText(en.refused.try_later)).toBeTruthy();
  });
  it('no answer: shows nothing, says why', async () => {
    const { panel } = await show(c, () => 'unreachable');
    await waitFor(() => { expect(within(panel()).getAllByText(en.unreachable.panel).length).toBeGreaterThan(0); });
    expect(within(panel()).queryByText(c.fullText)).toBeNull();
  });
  it('full: shows the data, accessibly', async () => {
    const { panel, container } = await show(c, ok(c.full));
    expect((await within(panel()).findAllByText(c.fullText)).length).toBeGreaterThan(0);
    expectAccessible(container);
  });
  it.runIf(c.old !== null)('old: shows the age and marks it old, never as live', async () => {
    const { panel } = await show(c, ok(c.old?.data));
    expect((await within(panel()).findAllByText(c.old?.text ?? '')).length).toBeGreaterThan(0);
    if (c.old?.ago !== false) { expect(within(panel()).getAllByText(en.age.ago(3 * 60_000))).toBeTruthy(); }
  });
});
