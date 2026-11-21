import { fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { DestinationView } from '../../api/types';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok } from '../../test/fakeEngine';
import { AT, machines, profile, readings, sources } from '../../test/samples';
import { SiteScreen } from './SiteScreen';

const t = en.site;
const f = en.source.facts;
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
    // Kyubi holds the model and the sealed log; nothing not in this version is mentioned.
    expect(screen.getByText(t.uncertain(1))).toBeTruthy();
    expect(screen.queryByText(t.notInVersion)).toBeNull();
    // Machines below.
    expect(await screen.findByText('Press 1')).toBeTruthy();
    // Adding a source is a plain link under the In boxes.
    const add = within(inbound).getByRole('link', { name: t.addSource });
    expect(add.getAttribute('href')).toBe('#/setup?step=sources');
    expect(add.className).toBe('flow-add');
    expectAccessible(container);
  });

  it('shows the selected box at the right, the first source until another is picked', async () => {
    const { node } = engineFor({ 'look:sources': ok(site), 'look:machines': ok(machines) }, <SiteScreen />);
    render(node);
    const first = await screen.findByRole('complementary', { name: t.selected(t.in) });
    expect(within(first).getByText('press-1')).toBeTruthy();
    expect(within(first).getByRole('link', { name: t.open('press-1') }).getAttribute('href')).toBe('#/site?tab=in&selected=source%3Apress-1');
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
    // Nothing is down: adding a source is the screen's one action.
    expect(container.querySelectorAll('[data-primary]')).toHaveLength(1);
  });
});

describe('Site tabs', () => {
  it('lists the sources at the left and shows the picked one in full with its readings', async () => {
    window.location.hash = '#/site?tab=in&selected=source%3Apress-2';
    const { node } = engineFor({ 'look:sources': ok(sources), 'look:readings': ok(readings) }, <SiteScreen />);
    const { container } = render(node);
    expect(await screen.findByRole('heading', { level: 2, name: /press-2/ })).toBeTruthy();
    expect(screen.getByText('connection refused')).toBeTruthy();
    expect(screen.getByText('test-adapter')).toBeTruthy();
    expect(await screen.findByText('Plant/Press 1/oil temperature')).toBeTruthy();
    expect(within(screen.getByRole('group', { name: t.sections })).getByRole('button', { name: /^In/ }).getAttribute('aria-pressed')).toBe('true');
    fireEvent.click(screen.getByRole('button', { name: /press-1/ }));
    expect(await screen.findByRole('heading', { level: 2, name: /press-1/ })).toBeTruthy();
    expectAccessible(container);
  });

  it('shows where each machine\'s signals come from and its newest reading', async () => {
    const last = { source: 'press-7', address: 'D:1', point: 'oil', meaning: null, value: '41.5', unit: '°C', quality: null, at_ms: AT, gap: null, unconfirmed: false };
    const withLast = { ...machines, page: { ...machines.page, items: machines.page.items.map((m) => ({ ...m, sources: ['press-7'], last })) } };
    const { node } = engineFor({ 'look:sources': ok(site), 'look:machines': ok(withLast) }, <SiteScreen />);
    render(node);
    expect(await screen.findByText('press-7')).toBeTruthy();
    expect(screen.getByText(t.lastValue('41.5', '°C', en.shortWhen(AT)))).toBeTruthy();
  });

  it('shows each source\'s and output\'s flow from the flows read side once it answers', async () => {
    window.location.hash = '#/site?tab=in&selected=source%3Apress-1';
    const flows = {
      at_ms: AT,
      sources: [{ source: 'press-1', window_readings: 600, window_s: 60, reconnects_24h: 2, gaps_24h: 1, missing_ms_24h: 42_000, connected_since_ms: AT - 3_600_000, last_reading_ms: AT }],
      outputs: [{ output: 'plant-history', records_per_second: 120, acknowledged: 4096, sends: { shapes: ['kokonoe-json'], targets: [{ label: 'Table', value: 'readings' }], batch_records: 500 } }],
      not_tracked: 0,
    };
    const { node } = engineFor({ 'look:sources': ok(site), 'look:readings': ok(readings), 'look:flows': ok(flows) }, <SiteScreen />);
    const { container } = render(node);
    expect(await screen.findByText(f.rateOver(600, 60))).toBeTruthy();
    expect(screen.getByText(f.gapsMissing(1, 42_000))).toBeTruthy();
    expect(screen.getByText(f.reconnects)).toBeTruthy();
    expectAccessible(container);
    fireEvent.click(within(screen.getByRole('group', { name: t.sections })).getByRole('button', { name: /^Out/ }));
    expect(await screen.findByText('kokonoe-json')).toBeTruthy();
    expect(screen.getByText('readings')).toBeTruthy();
    expect(screen.getByText(f.perSecond(120))).toBeTruthy();
    expect(screen.getByText(f.sealOrder)).toBeTruthy();
  });

  it('shows what the sealed log holds, its chain check and newest record, and a break as a fault', async () => {
    window.location.hash = '#/site?tab=kept';
    const k = en.source.kept;
    const kept = { records: 48_213, kinds: [{ kind: 'RawPayload', records: 48_120 }, { kind: 'SomethingNew', records: 93 }], head: { id: 48_213, hash: 'ab'.repeat(32) }, check: { state: 'holds', from: 1 } };
    const { node } = engineFor({ 'look:sources': ok(site), 'look:kept': ok(kept) }, <SiteScreen />);
    const { container } = render(node);
    expect(await screen.findByText(k.holdsFrom(1))).toBeTruthy();
    expect(screen.getByText(en.count(48_213))).toBeTruthy();
    expect(screen.getByText('Readings')).toBeTruthy();
    expect(screen.getByText('SomethingNew')).toBeTruthy();
    expect(screen.getByText('ab'.repeat(32))).toBeTruthy();
    expectAccessible(container);
  });

  it('says where the sealed log\'s chain breaks, and that nothing was changed', async () => {
    window.location.hash = '#/site?tab=kept';
    const k = en.source.kept;
    const kept = { records: 20, kinds: [], head: null, check: { state: 'broken', at: 12, reason: 'previous hash mismatch' } };
    const { node } = engineFor({ 'look:sources': ok(site), 'look:kept': ok(kept) }, <SiteScreen />);
    render(node);
    expect((await screen.findByRole('alert')).textContent).toBe(k.broken(12, 'previous hash mismatch'));
    expect(screen.getByText(k.brokenShort(12))).toBeTruthy();
  });

  it('shows an output, the sealed log, and the writes with their limits, waiting requests and last writes', async () => {
    window.location.hash = '#/site?tab=out';
    const w = en.writes;
    const writes = {
      points: [{ alias: 'speed-sp', source: 'pump-1', address: 'pump-1/speed_sp', minimum: -100, maximum: 100, max_step: 10, ttl_ms: 600_000 }],
      approvers: 1,
      waiting: [{ id: 'w-3', source: 'pump-1', address: 'pump-1/speed_sp', value: -5, by: 'consumer-a', at_ms: AT, expires_ms: AT + 600_000, reason: 'slow down' }],
      last: [{ id: 'w-1', source: 'pump-1', address: 'pump-1/speed_sp', value: 40, outcome: 'confirmed', at_ms: AT - 60_000 }],
      not_kept: 0,
    };
    const { node } = engineFor({ 'look:sources': ok(site), 'look:writes': ok(writes) }, <SiteScreen />);
    const { container } = render(node);
    expect(await screen.findByRole('heading', { level: 2, name: /plant-history/ })).toBeTruthy();
    expect(screen.getByText('40')).toBeTruthy();
    const tabs = screen.getByRole('group', { name: t.sections });
    fireEvent.click(within(tabs).getByRole('button', { name: t.tabs.kept }));
    expect(await screen.findByText(en.source.kept.bytes(1024))).toBeTruthy();
    fireEvent.click(within(tabs).getByRole('button', { name: t.tabs.writes }));
    expect(window.location.hash).toContain('tab=writes');
    expect(await screen.findByText(w.policy(1))).toBeTruthy();
    expect(screen.getByText(w.limits(-100, 100, 10))).toBeTruthy();
    expect(screen.getByText(w.set('pump-1 pump-1/speed_sp', -5))).toBeTruthy();
    expect(screen.getByText(w.outcomes.confirmed)).toBeTruthy();
    // Read only: nothing on the page approves or sends a write.
    expect(screen.queryByRole('button', { name: /approve|refuse|send/i })).toBeNull();
    expectAccessible(container);
  });

  it('says plainly when no point may be written from this box', async () => {
    window.location.hash = '#/site?tab=writes';
    const { node } = engineFor({ 'look:sources': ok(site), 'look:writes': ok({ points: [], approvers: 0, waiting: [], last: [], not_kept: 0 }) }, <SiteScreen />);
    render(node);
    expect(await screen.findByText(en.writes.none)).toBeTruthy();
  });
});
