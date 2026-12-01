import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { DestinationView } from '../../api/types';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, refuse } from '../../test/fakeEngine';
import { AT, machines, profile, readings, sources } from '../../test/samples';
import { SiteScreen } from './SiteScreen';

const t = en.site;
const f = en.source.facts;
const failing: DestinationView = { id: 'plant-history', profile: { ...profile, protocol: 'SQL' }, state: 'down', cause: 'connection refused', at_ms: null, backlog: 40, down_since_ms: AT };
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
    expect(document.body.textContent).not.toMatch(/not available|in this version/iu);
    // The sealed log is called that, one word for one thing (never "Kept").
    expect(document.body.textContent).toContain(t.log);
    expect(screen.queryByText('Kept')).toBeNull();
    // Machines below.
    expect(await screen.findByText('Press 1')).toBeTruthy();
    // Something is down: the fault banner's fix is the screen's one filled action, never Add a source.
    const add = within(inbound).getByRole('link', { name: t.addSource });
    expect(add.getAttribute('href')).toBe('#/setup?step=sources');
    expect(add.hasAttribute('data-primary')).toBe(false);
    const primaries = container.querySelectorAll('[data-primary]');
    expect(primaries).toHaveLength(1);
    expect(screen.getByRole('alert', { name: en.r2.faultTitle }).contains(primaries[0] ?? null)).toBe(true);
    expectAccessible(container);
  });

  it('shows the selected box at the right, the worst one until another is picked', async () => {
    const { node } = engineFor({ 'look:sources': ok(site), 'look:machines': ok(machines) }, <SiteScreen />);
    render(node);
    // press-2 is down and press-1 flowing: the failing source is shown first, never the first in the list.
    const first = await screen.findByRole('complementary', { name: t.selected(t.in) });
    expect(within(first).getByText('press-2')).toBeTruthy();
    expect(within(first).queryByText('press-1')).toBeNull();
    expect(within(first).getByRole('link', { name: t.open('press-2') }).getAttribute('href')).toBe('#/site?tab=in&selected=source%3Apress-2');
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
  it('shows a held output as a fault, with its reason and the fix, on the banner and its detail', async () => {
    window.location.hash = '#/site?tab=out&selected=output%3Atest-db';
    const healthy = { ...sources, sources: sources.sources.map((source) => ({ ...source, state: 'up' as const, cause: null })) };
    const db: DestinationView = { id: 'test-db', profile: { ...profile, protocol: 'SQL' }, state: 'up', cause: null, at_ms: AT, backlog: 12, down_since_ms: null };
    const reason = 'contract broken: `reading.quality` was text, is now integer';
    const held = { outputs: [{ output: 'test-db', contract: null, fit: { state: 'unknown' }, proposal: null, paused: reason, paused_since_ms: AT - 60_000, parts: [], fields: [], objects: [], schema: null, template: null }] };
    const { node } = engineFor({ 'look:sources': ok({ ...healthy, overview: { ...healthy.overview, outputs: [db] } }), 'look:output_contracts': ok(held) }, <SiteScreen />);
    const { container } = render(node);
    // The banner says held until fixed with the reason (never "stopped", never merely "late"),
    // and what it reaches in plant words, never the box's id.
    const banner = await screen.findByRole('alert', { name: en.r2.faultTitle });
    expect(banner.textContent).toContain('test-db');
    expect(banner.textContent).toContain(en.r3.heldBecause(reason));
    expect(banner.textContent).not.toContain(en.r3.stoppedAt('test-db'));
    expect(banner.textContent).toContain(en.r3.outputReaches('test-db'));
    expect(banner.textContent).not.toContain(sources.overview.collector);
    // Since when the engine holds it, so a later hold of the same output shows again.
    expect(banner.querySelector('time')?.getAttribute('dateTime')).toBe(new Date(AT - 60_000).toISOString());
    // The detail's badge says held until fixed, in the fault colour, and how to fix it.
    const badge = await screen.findByText(en.site.states.held);
    expect(badge.className).toContain('state-fault');
    expect(screen.getByRole('link', { name: en.source.map.fix }).getAttribute('href')).toBe('#/setup?step=outputs&change=test-db');
    // One announcement: the banner. The detail's cause is plain text, read in full.
    expect(screen.getAllByRole('alert')).toHaveLength(1);
    const cause = screen.getByText(reason, { exact: false, selector: '.field-problem' });
    expect(cause.hasAttribute('aria-label')).toBe(false);
    expectAccessible(container);
  });

  it('shows no fault banner until the held outputs are known, so it never flashes one set of faults first', async () => {
    const { node } = engineFor({ 'look:sources': ok(site), 'look:machines': ok(machines), 'look:output_contracts': () => 'hang' }, <SiteScreen />);
    render(node);
    // The site is drawn (press-2 is down), but the held outputs are still unanswered.
    expect(await screen.findByText('Press 1')).toBeTruthy();
    expect(screen.queryByRole('alert', { name: en.r2.faultTitle })).toBeNull();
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
    expect(await screen.findByText('oil temperature')).toBeTruthy();
    expect(within(screen.getByRole('group', { name: t.sections })).getByRole('button', { name: /^In/ }).getAttribute('aria-pressed')).toBe('true');
    fireEvent.click(screen.getByRole('button', { name: /press-1/ }));
    expect(await screen.findByRole('heading', { level: 2, name: /press-1/ })).toBeTruthy();
    expectAccessible(container);
  });

  it('shows where each machine\'s signals come from and its newest reading', async () => {
    const last = { source: 'press-7', address: 'D:1', point: 'oil', meaning: null, value: '41.5', unit: '°C', quality: null, at_ms: AT, gap: null, unconfirmed: false, parts: [] };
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
      replaying: null,
    };
    const { node } = engineFor({ 'look:sources': ok(site), 'look:readings': ok(readings), 'look:flows': ok(flows) }, <SiteScreen />);
    const { container } = render(node);
    expect(await screen.findByText(f.rateOver(600, 60))).toBeTruthy();
    expect(screen.getByText(f.missingFor(42_000))).toBeTruthy();
    expect(screen.getByText(f.reconnects)).toBeTruthy();
    for (const label of [f.last, f.connectedSince]) {
      const date = screen.getByText(label).parentElement?.querySelector('.age-first time');
      expect(date?.textContent).toBe(date?.getAttribute('title'));
      expect(date?.getAttribute('datetime')).toBeTruthy();
    }
    expectAccessible(container);
    fireEvent.click(within(screen.getByRole('group', { name: t.sections })).getByRole('button', { name: /^Out/ }));
    expect(await screen.findByText('kokonoe-json')).toBeTruthy();
    expect(screen.getByText('readings')).toBeTruthy();
    expect(screen.getByText(f.perSecond(120))).toBeTruthy();
    expect(screen.getByText(f.sealOrder)).toBeTruthy();
  });

  it('shows the sealed log\'s account even when the log size is not measured', async () => {
    window.location.hash = '#/site?tab=kept';
    const kept = { records: 25_033, kinds: [{ kind: 'RawPayload', records: 24_208 }, { kind: 'SourcePosition', records: 819 }], head: { id: 25_033, hash: 'cd'.repeat(32) }, check: { state: 'holds', from: 1 } };
    const unmeasured = { ...sources, overview: { ...sources.overview, log_bytes: null, capacity_bytes: null } };
    render(engineFor({ 'look:sources': ok(unmeasured), 'look:kept': ok(kept), 'look:readings': ok(readings) }, <SiteScreen />).node);
    expect(await screen.findByText(en.count(25_033))).toBeTruthy();
    expect(screen.getByText(en.count(24_208))).toBeTruthy();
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
    // The head hash short, the whole on hover.
    expect(screen.getByText(`${'ab'.repeat(6)}…`).getAttribute('title')).toBe('ab'.repeat(32));
    expectAccessible(container);
  });

  it('says where the sealed log\'s chain breaks, and that nothing was changed', async () => {
    window.location.hash = '#/site?tab=kept';
    const k = en.source.kept;
    const kept = { records: 20, kinds: [], head: null, check: { state: 'broken', at: 12, reason: 'previous hash mismatch' } };
    const { node } = engineFor({ 'look:sources': ok(site), 'look:kept': ok(kept) }, <SiteScreen />);
    render(node);
    // Data at risk is said first on the tab; the fault banner is a separate alert.
    await waitFor(() => { expect(screen.getAllByRole('alert').map((a) => a.textContent)).toContain(k.broken(12, 'previous hash mismatch')); });
    expect(screen.getByText(k.brokenShort(12))).toBeTruthy();
  });

  it('shows an output, the sealed log, and the writes with their limits, waiting requests and last writes', async () => {
    window.location.hash = '#/site?tab=out';
    const w = en.writes;
    const writes = {
      points: [{ alias: 'speed-sp', source: 'pump-1', address: 'pump-1/speed_sp', minimum: -100, maximum: 100, max_step: 10, ttl_ms: 600_000, business: false }],
      approvers: 1,
      waiting: [{ id: 'w-3', source: 'pump-1', address: 'pump-1/speed_sp', value: -5, by: 'consumer-a', at_ms: AT, expires_ms: AT + 600_000, reason: 'slow down', fields: [] }],
      last: [{ id: 'w-1', source: 'pump-1', address: 'pump-1/speed_sp', value: 40, outcome: 'confirmed', at_ms: AT - 60_000 }],
      not_kept: 0,
      policy: null,
      you_request: false,
      you_approve: false,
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
    // Neither a requester nor an approver: nothing on the page approves or asks for a write.
    expect(screen.queryByRole('button', { name: /approve|refuse|ask/i })).toBeNull();
    expect(screen.getByText(w.approveWhere)).toBeTruthy();
    expectAccessible(container);
  });

  it('says plainly when no point may be written from this box', async () => {
    window.location.hash = '#/site?tab=writes';
    const { node } = engineFor({ 'look:sources': ok(site), 'look:writes': ok({ points: [], approvers: 0, waiting: [], last: [], not_kept: 0, policy: null, you_request: false, you_approve: false }) }, <SiteScreen />);
    render(node);
    expect(await screen.findByText(en.writes.none)).toBeTruthy();
  });

  describe('Writes actions', () => {
    const w = en.writes;
    const POLICY = '5e'.repeat(32);
    const point = { alias: 'speed-sp', source: 'pump-1', address: 'pump-1/speed_sp', minimum: -100, maximum: 100, max_step: 10, ttl_ms: 600_000, business: false };
    const asked = { id: 'w-3', source: 'pump-1', address: 'pump-1/speed_sp', value: -5, by: 'consumer-a', at_ms: AT, expires_ms: AT + 600_000, reason: 'slow down', fields: [] };
    const view = (over = {}) => ({ points: [point], approvers: 1, waiting: [asked], last: [], not_kept: 0, policy: POLICY, you_request: false, you_approve: true, ...over });
    const engine = (over = {}, extra = {}) => ({
      'look:sources': ok(site),
      'look:writes': ok(view(over)),
      '/v1/writes/review': ok({ state: 'ready', value: { digest: 'cd'.repeat(32), expires_at_ms: AT, approval_required: false } }),
      '/v1/writes/apply': ok({ id: 'change-1' }),
      '/v1/jobs/progress': ok({ state: 'complete', result: null }),
      ...extra,
    });

    it('an approver approves or refuses a waiting request on the policy they saw', async () => {
      window.location.hash = '#/site?tab=writes';
      const { node, fake } = engineFor(engine(), <SiteScreen />);
      const { container } = render(node);
      fireEvent.click(await screen.findByRole('button', { name: w.approve }));
      await waitFor(() => {
        expect(fake.calls.find((c) => c.path === '/v1/writes/apply')).toBeTruthy();
      });
      expect(fake.calls.find((c) => c.path === '/v1/writes/review')?.body).toEqual({ resource: 'write', candidate: { id: 'w-3', digest: POLICY }, change: { change: 'approve', id: 'w-3' } });
      expect(await screen.findByText(w.handed)).toBeTruthy();
      fireEvent.click(screen.getByRole('button', { name: w.refuse }));
      await waitFor(() => {
        expect(fake.calls.filter((c) => c.path === '/v1/writes/review').at(-1)?.body.change).toEqual({ change: 'refuse', id: 'w-3' });
      });
      // Nobody asks for a write here unless they may.
      expect(screen.queryByRole('form', { name: w.ask })).toBeNull();
      expectAccessible(container);
    });

    it('a work order waits with its fields and is decided like a write; nobody asks one here by value', async () => {
      window.location.hash = '#/site?tab=writes';
      const order = { alias: 'work-order', source: 'openmaint', address: 'open-work-order', minimum: 0, maximum: 0, max_step: 0, ttl_ms: 600_000, business: true };
      const wo = { id: 'wo-1', source: 'openmaint', address: 'open-work-order', value: 0, by: 'rule-vibration', at_ms: AT, expires_ms: AT + 600_000, reason: 'vibration high', fields: [{ name: 'asset', value: '101' }, { name: 'description', value: 'inspect bearing' }] };
      const { node, fake } = engineFor(engine({ points: [order], waiting: [wo], you_request: true }), <SiteScreen />);
      const { container } = render(node);
      expect(await screen.findByText(w.create('openmaint', 'open-work-order'))).toBeTruthy();
      expect(screen.getByText('asset 101 · description inspect bearing')).toBeTruthy();
      expect(screen.getByText(w.business)).toBeTruthy();
      // Only device points take a value here.
      expect(screen.queryByRole('form', { name: w.ask })).toBeNull();
      fireEvent.click(screen.getByRole('button', { name: w.approve }));
      await waitFor(() => {
        expect(fake.calls.find((c) => c.path === '/v1/writes/review')?.body.change).toEqual({ change: 'approve', id: 'wo-1' });
      });
      expectAccessible(container);
    });

    it('a requester asks for a value; outside the limits or without a reason it is not sent', async () => {
      window.location.hash = '#/site?tab=writes';
      const { node, fake } = engineFor(engine({ you_request: true, you_approve: false, waiting: [] }), <SiteScreen />);
      const { container } = render(node);
      const form = await screen.findByRole('form', { name: w.ask });
      const send = within(form).getByRole('button', { name: w.send });
      fireEvent.change(within(form).getByLabelText(w.value('speed-sp')), { target: { value: '400' } });
      expect(within(form).getByText(w.outside(-100, 100))).toBeTruthy();
      expect(send).toHaveProperty('disabled', true);
      fireEvent.change(within(form).getByLabelText(w.value('speed-sp')), { target: { value: '45' } });
      expect(send).toHaveProperty('disabled', true);
      fireEvent.change(within(form).getByLabelText(w.reason), { target: { value: 'next batch runs faster' } });
      fireEvent.click(send);
      await waitFor(() => {
        expect(fake.calls.find((c) => c.path === '/v1/writes/review')?.body).toEqual({ resource: 'write', candidate: { id: 'speed-sp', digest: POLICY }, change: { change: 'request', point: 'speed-sp', value: 45, reason: 'next batch runs faster', replace: false } });
      });
      // Not an approver: no approve button.
      expect(screen.queryByRole('button', { name: w.approve })).toBeNull();
      expectAccessible(container);
    });

    it('a request already waiting on the point must be replaced on purpose', async () => {
      window.location.hash = '#/site?tab=writes';
      const { node, fake } = engineFor(engine({ you_request: true, you_approve: false }), <SiteScreen />);
      render(node);
      const form = await screen.findByRole('form', { name: w.ask });
      expect(within(form).getByText(w.busy)).toBeTruthy();
      fireEvent.change(within(form).getByLabelText(w.value('speed-sp')), { target: { value: '1' } });
      fireEvent.change(within(form).getByLabelText(w.reason), { target: { value: 'changed my mind' } });
      const send = within(form).getByRole('button', { name: w.send });
      expect(send).toHaveProperty('disabled', true);
      fireEvent.click(within(form).getByLabelText(w.replace));
      fireEvent.click(send);
      await waitFor(() => {
        expect(fake.calls.find((c) => c.path === '/v1/writes/review')?.body.change).toEqual({ change: 'request', point: 'speed-sp', value: 1, reason: 'changed my mind', replace: true });
      });
    });

    it('says why when the engine refuses', async () => {
      window.location.hash = '#/site?tab=writes';
      const { node } = engineFor(engine({}, { '/v1/writes/review': refuse(409, 'conflict') }), <SiteScreen />);
      render(node);
      fireEvent.click(await screen.findByRole('button', { name: w.approve }));
      expect(await screen.findByText(en.refused.conflict)).toBeTruthy();
    });

    it('when the gateway is not running, nothing can be approved', async () => {
      window.location.hash = '#/site?tab=writes';
      const stopped = engineFor(engine({ policy: null }), <SiteScreen />);
      render(stopped.node);
      expect(await screen.findByText(w.gatewayNotRunning)).toBeTruthy();
      expect(screen.queryAllByRole('button', { name: w.approve })).toHaveLength(0);
    });
  });
});
