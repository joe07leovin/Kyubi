import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { NameGroup, NameGroupsView } from '../api/types';
import { en } from '../strings/en';
import { expectAccessible } from '../test/a11y';
import { engineFor, ok, settings } from '../test/fakeEngine';
import { NameGroups } from './NameGroups';

const m = en.model;
const g = m.groups;
const tagOf = (name: string) => ({ device: 'plc-1', address: name });
const group = (key: string, by: NameGroup['by'], label: string, proposed: string, names: readonly string[]): NameGroup => ({
  key, by, label, proposed, count: names.length, digest: `digest-${key}`,
  preview: names.slice(0, 5).map((n) => ({ tag: tagOf(n), name: n, proposed: proposed === '' ? 'speed' : proposed })),
});
const view: NameGroupsView = {
  view: 'view-1',
  sure_at_percent: 80,
  sure: group('sure', 'sure', '', '', ['TT101_PV', 'TT102_PV', 'TT103_PV', 'TT104_PV', 'TT105_PV', 'TT106_PV']),
  likely: [group('p:VSD*_SPEED→drive speed', 'pattern', 'VSD*_SPEED', 'drive speed', ['VSD1_SPEED', 'VSD2_SPEED', 'VSD3_SPEED'])],
  likely_not_shown: 0,
  unknown: [
    { tag: tagOf('P1_X'), name: 'P1_X', machine: 'P-205', machine_tags: 2, reason: 'No known pattern matched.' },
    { tag: tagOf('P1_Y'), name: 'P1_Y', machine: 'P-205', machine_tags: 2, reason: 'No known pattern matched.' },
    { tag: tagOf('Z9'), name: 'Z9', machine: '', machine_tags: 1, reason: 'Looks like a spare.', missing: ['Machine', 'Area'] },
  ],
  unknown_total: 3,
};
const reviewed = ok({ state: 'ready', value: { digest: 'd1', expires_at_ms: 1, approval_required: false } });
const applied = { '/v1/context/review': reviewed, '/v1/context/apply': ok({ id: 'change-1' }), '/v1/jobs/progress': ok({ state: 'complete', result: null }) };
const mount = (routes: Parameters<typeof engineFor>[0]) => engineFor({ 'look:name_groups': ok(view), ...routes }, <NameGroups />, { settings: { ...settings, refresh_ms: 60_000 } });

describe('NameGroups', () => {
  it('shows Sure, Likely and Unknown, each previewed, biggest machine first', async () => {
    const { node } = mount(applied);
    const { container } = render(node);
    expect(await screen.findByRole('heading', { name: g.sure(6) })).toBeTruthy();
    expect(screen.getByText(g.sureSub(80))).toBeTruthy();
    expect(screen.getByText(g.andMore(1))).toBeTruthy();
    expect(screen.getByText('VSD1_SPEED → drive speed')).toBeTruthy();
    const unknown = screen.getByRole('region', { name: g.unknown(3) });
    expect(within(unknown).getByText('Needs a machine and an area')).toBeTruthy();
    const lines = within(unknown).getAllByText(/to name$/).map((e) => e.textContent);
    expect(lines).toEqual([g.machineLine('P-205', 2), g.machineLine('', 1)]);
    expectAccessible(container);
  });

  it('accepts all Sure names only after asking, exactly as shown, in one change', async () => {
    const { fake, node } = mount(applied);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: g.acceptAll(6) }));
    expect(fake.calls.some((c) => c.path === '/v1/context/review')).toBe(false);
    const dialog = screen.getByRole('dialog', { name: g.acceptTitle(6, g.sureGroup) });
    fireEvent.click(within(dialog).getByRole('button', { name: m.confirm }));
    expect(await screen.findByRole('status', { name: m.done })).toBeTruthy();
    const review = fake.calls.find((c) => c.path === '/v1/context/review');
    expect(review?.body).toMatchObject({ candidate: { digest: 'view-1' }, edit: { edit: 'confirm_group', key: 'sure', count: 6, digest: 'digest-sure' } });
    expect(JSON.stringify(review?.body)).not.toContain('fix_past_from');
  });

  it('fixes the past from a time that has passed, and refuses one still to come', async () => {
    const { fake, node } = mount(applied);
    render(node);
    const likely = await screen.findByRole('button', { name: g.accept(3) });
    fireEvent.click(screen.getByLabelText(g.fixPast));
    const from = screen.getByLabelText(g.fixPastFrom);
    fireEvent.change(from, { target: { value: '2999-01-01T00:00' } });
    expect(screen.getByText(g.fixPastFuture)).toBeTruthy();
    expect(likely.hasAttribute('disabled')).toBe(true);
    fireEvent.change(from, { target: { value: '2020-03-04T05:06' } });
    expect(likely.hasAttribute('disabled')).toBe(false);
    fireEvent.click(likely);
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: m.confirm }));
    await waitFor(() => { expect(fake.calls.some((c) => c.path === '/v1/context/review')).toBe(true); });
    const review = fake.calls.find((c) => c.path === '/v1/context/review');
    expect(review?.body).toMatchObject({ edit: { edit: 'confirm_group', key: 'p:VSD*_SPEED→drive speed', fix_past_from: new Date('2020-03-04T05:06').getTime() } });
  });

  it('says plainly when a group changed since it was shown, and reads the groups again', async () => {
    let reads = 0;
    const { node } = mount({
      'look:name_groups': () => { reads += 1; return { status: 200, body: view }; },
      '/v1/context/review': () => ({ status: 409, body: { error: 'conflict' } }),
    });
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: g.acceptAll(6) }));
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: m.confirm }));
    expect(await screen.findByRole('alert')).toBeTruthy();
    await waitFor(() => { expect(reads).toBeGreaterThan(1); });
  });
});
