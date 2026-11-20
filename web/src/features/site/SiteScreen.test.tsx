import { fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { DestinationView } from '../../api/types';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok } from '../../test/fakeEngine';
import { AT, machines, profile, readings, sources } from '../../test/samples';
import { SiteScreen } from './SiteScreen';
import { SourceScreen } from './SourceScreen';

const t = en.site;
const failing: DestinationView = { id: 'plant-history', profile: { ...profile, protocol: 'SQL' }, state: 'down', cause: 'connection refused', at_ms: null, backlog: 40 };
const site = { ...sources, overview: { ...sources.overview, outputs: [failing] } };

afterEach(() => {
  window.location.hash = '';
});

describe('Site', () => {
  it('draws each source and output as its own box with its own arrow and state, Kyubi between them', async () => {
    const { node } = engineFor({ 'look:sources': ok(site), 'look:machines': ok(machines) }, <SiteScreen />);
    const { container } = render(node);
    const inbound = await screen.findByRole('region', { name: t.boxes(t.in, 2) });
    expect(within(inbound).getAllByRole('button')).toHaveLength(2);
    expect(within(inbound).getByText(t.failing(1))).toBeTruthy();
    // One arrow per adapter, each saying its own state in words.
    const arrows = screen.getByRole('list', { name: t.links });
    expect(within(arrows).getByText(t.link('press-1', t.kyubi, t.states.flowing))).toBeTruthy();
    expect(within(arrows).getByText(t.link('press-2', t.kyubi, t.states.down))).toBeTruthy();
    expect(within(arrows).getByText(t.link(t.kyubi, 'plant-history', t.states.down))).toBeTruthy();
    // Kyubi holds the model, rules, the sealed log and vault; what is not built says so.
    expect(screen.getByText(t.uncertain(1))).toBeTruthy();
    expect(screen.getAllByText(t.notInVersion)).toHaveLength(2);
    // Machines below.
    expect(await screen.findByText('Press 1')).toBeTruthy();
    // A source is down, so the fault's own action is the one primary; adding steps back.
    expect(container.querySelectorAll('[data-primary]')).toHaveLength(0);
    expect(screen.getByRole('link', { name: t.addSource }).getAttribute('href')).toBe('#/setup?step=sources');
    expectAccessible(container);
  });

  it('shows the selected box at the right, the first source until another is picked', async () => {
    const { node } = engineFor({ 'look:sources': ok(site), 'look:machines': ok(machines) }, <SiteScreen />);
    render(node);
    const first = await screen.findByRole('complementary', { name: t.selected(t.in) });
    expect(within(first).getByText('press-1')).toBeTruthy();
    expect(within(first).getByRole('link', { name: t.open('press-1') }).getAttribute('href')).toBe('#/site/source?source=press-1');
    fireEvent.click(screen.getByRole('button', { name: /plant-history/ }));
    const output = await screen.findByRole('complementary', { name: t.selected(t.out) });
    expect(within(output).getByText('connection refused')).toBeTruthy();
    expect(within(output).getByText('40')).toBeTruthy();
    expect(window.location.hash).toContain('selected=output');
  });

  it('marks a source whose last reading is older than the stale time as stale, never flowing', async () => {
    const old = { ...sources, sources: [{ ...sources.sources[0], source: 'press-1', state: 'up', cause: null, last_received_ms: AT - 3 * 60_000 } as const] };
    const { node } = engineFor({ 'look:sources': ok(old), 'look:machines': ok(machines) }, <SiteScreen />);
    const { container } = render(node);
    const arrows = await screen.findByRole('list', { name: t.links });
    expect(within(arrows).getByText(t.link('press-1', t.kyubi, t.states.stale))).toBeTruthy();
    // Nothing is down: adding a source is the one primary action.
    expect(container.querySelectorAll('[data-primary]')).toHaveLength(1);
  });
});

describe('Source detail', () => {
  it('shows how it is now, the plant side and its package; signals one tab away', async () => {
    window.location.hash = '#/site/source?source=press-2';
    const { node } = engineFor({ 'look:sources': ok(sources), 'look:readings': ok(readings) }, <SourceScreen />);
    const { container } = render(node);
    expect(await screen.findByText(t.states.down)).toBeTruthy();
    expect(screen.getByRole('heading', { level: 1, name: 'press-2' })).toBeTruthy();
    expect(screen.getByText('connection refused')).toBeTruthy();
    expect(screen.getByText('test-adapter')).toBeTruthy();
    expectAccessible(container);
    fireEvent.click(screen.getByRole('button', { name: en.source.tabs.signals }));
    expect(await screen.findByText('Plant/Press 1/oil temperature')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: en.source.tabs.history }));
    expect(screen.getByText(en.unavailable)).toBeTruthy();
  });

  it('says so when the source is not among this site’s sources', async () => {
    window.location.hash = '#/site/source?source=no-such-source';
    render(engineFor({ 'look:sources': ok(sources) }, <SourceScreen />).node);
    expect(await screen.findByText(en.source.missing)).toBeTruthy();
  });
});
