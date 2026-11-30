import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it } from 'vitest';
import type { TagPatternView } from '../../api/types';
import { tagDigest } from '../../lib/tagDigest';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok } from '../../test/fakeEngine';
import { sources } from '../../test/samples';
import { SiteScreen } from './SiteScreen';

const t = en.tags;
const plc = (address: string) => ({ device: 'plc-packing', address });
const pattern = {
  separator: '-',
  positions: [
    { role: 'site', proposed: 'the same in every name', typed: false, meanings: { DUB: 'Dublin' } },
    { role: 'area', proposed: null, typed: false, meanings: { PK1: 'Packing 1', PK2: 'Packing 2' } },
    { role: 'equipment', proposed: null, typed: true, meanings: { P: 'Pump', V: 'Valve' } },
    { role: 'signal', proposed: null, typed: false, meanings: { SPD: 'speed', PRS: 'pressure' } },
  ],
};
const view = (over: Partial<TagPatternView> = {}): TagPatternView => ({
  view: 'v1',
  example: 'DUB-PK2-P101-SPD',
  patterned: 1198,
  missing: [],
  sources: ['plc-packing'],
  levels: [{ column: 'site', header: 'Site' }, { column: 'area', header: 'Area' }, { column: 'equipment', header: 'Equipment' }, { column: 'signal', header: 'Signal' }],
  pattern,
  positions: [
    { role: 'site', typed: false, distinct: 1, values: [{ value: 'DUB', meaning: 'Dublin', count: 1240, unit: null, measure: null }], not_shown: 0, proposal: null },
    { role: 'area', typed: false, distinct: 2, values: [{ value: 'PK1', meaning: 'Packing 1', count: 312, unit: null, measure: null }, { value: 'PK2', meaning: 'Packing 2', count: 298, unit: null, measure: null }], not_shown: 0, proposal: null },
    { role: 'equipment', typed: true, distinct: 186, values: [{ value: 'P', meaning: 'Pump', count: 64, unit: null, measure: null }, { value: 'V', meaning: 'Valve', count: 81, unit: null, measure: null }], not_shown: 0, proposal: null },
    { role: 'signal', typed: false, distinct: 2, values: [{ value: 'SPD', meaning: 'speed', count: 120, unit: 'rpm', measure: { measure: 'speed', unit: 'rpm', reason: 'the dictionary reads speed in SPD' } }, { value: 'PRS', meaning: 'pressure', count: 90, unit: 'bar', measure: null }], not_shown: 0, proposal: { role: 'signal', reason: 'the last part of every name: what is measured', confidence: 'high' } },
  ],
  total: 1240, placed: 0, waiting: 1240, fit: 2, fit_digest: 'f1'.repeat(32), misfit: 1,
  evidence: [{ id: 'drawing', label: 'Matches a drawing', needs_shift: false }],
  rows: {
    items: [
      { tag: plc('DB10.0'), name: 'DUB-PK2-P101-SPD', placed: false, fits: true, place: ['Dublin', 'Packing 2', 'Pump 101', 'speed'], why: 'fits pattern', last: '1,482 rpm', at_ms: 1 },
      { tag: plc('DB10.1'), name: 'DUB-PK2-P101-PRS', placed: false, fits: true, place: ['Dublin', 'Packing 2', 'Pump 101', 'pressure'], why: 'fits pattern', last: '3.4 bar', at_ms: 1 },
      { tag: plc('DB90.0'), name: 'FLOW_TOTAL_1', placed: false, fits: false, place: ['Dublin', 'Utilities', 'Flow meter 1', 'total'], confidence: 82, why: 'rises only, resets daily', last: '8,214 m³', at_ms: 1 },
    ],
    next: null,
  },
  listed: 3,
  ...over,
});
// The fit page lists only the tags that fit, as the engine does.
const byShow = (body: Record<string, unknown>) => {
  const all = view();
  return body.show === 'fit' ? { status: 200, body: { ...all, rows: { items: all.rows.items.filter((r) => r.fits), next: null } } } : { status: 200, body: all };
};
const engine = (over = {}) => ({
  'look:sources': ok(sources),
  'look:tag_pattern': byShow,
  '/v1/context/review': ok({ state: 'ready', value: { digest: 'cd'.repeat(32), expires_at_ms: 1, approval_required: false } }),
  '/v1/context/apply': ok({ id: 'change-1' }),
  '/v1/jobs/progress': ok({ state: 'complete', result: null }),
  ...over,
});

afterEach(() => { window.location.hash = ''; });

describe('Site › Tags', () => {
  it('groups the reviewed rows and preselects only those that fit', async () => {
    window.location.hash = '#/site?tab=tags';
    const { container } = render(engineFor(engine(), <SiteScreen />).node);
    expect(await screen.findByText(t.fitsGroup + ' 2')).toBeTruthy();
    expect(screen.getByText(t.suggestsGroup + ' 1')).toBeTruthy();
    expect(screen.getByRole('meter', { name: en.model.columns.confidence }).getAttribute('value')).toBe('82');
    expect(screen.getByText(t.confidencePercent(82))).toBeTruthy();
    expect(screen.getAllByRole('table')).toHaveLength(1);
    expect(screen.getByRole('button', { name: t.placeTags(2) })).toBeTruthy();
    expect(container.querySelector('.tags-pattern')).toHaveProperty('open', false);
    expect(screen.getByText('1,482 rpm')).toBeTruthy();
    expectAccessible(container);
  });

  it('places only the ticked rows with the chosen evidence and historical date, then undoes that batch', async () => {
    window.location.hash = '#/site?tab=tags';
    const { node, fake } = engineFor(engine(), <SiteScreen />);
    render(node);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('checkbox', { name: t.select('DUB-PK2-P101-PRS') }));
    await user.click(screen.getByText(t.history));
    await user.click(screen.getByLabelText(en.model.groups.fixPast));
    await user.type(screen.getByLabelText(en.model.groups.fixPastFrom), '2020-01-01T12:00');
    await user.click(screen.getByRole('button', { name: t.placeTags(1) }));
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByRole('button', { name: t.placeTags(1) })).toHaveProperty('disabled', true);
    await user.selectOptions(within(dialog).getByRole('combobox'), 'drawing');
    await user.click(within(dialog).getByRole('button', { name: t.placeTags(1) }));
    expect(await screen.findByText(t.placed(1))).toBeTruthy();
    expect(fake.calls.find(c => c.path === '/v1/context/review')?.body.edit).toMatchObject({
      edit: 'place', tags: [plc('DB10.0')], count: 1, digest: await tagDigest([plc('DB10.0')]), evidence: 'drawing', fix_past_from: new Date('2020-01-01T12:00').getTime(),
    });
    await user.click(screen.getByRole('button', { name: t.undo }));
    await waitFor(() => { expect(fake.calls.filter(c => c.path === '/v1/context/review').at(-1)?.body.edit).toEqual({ edit: 'unplace', tags: [plc('DB10.0')] }); });
  });

  it('asks no count check up to the engine\'s confirm_tags, whatever the page size', async () => {
    window.location.hash = '#/site?tab=tags';
    // 60 fit: more than a page (50), not more than confirm_tags (100).
    const some = (body: Record<string, unknown>) => { const r = byShow(body); return { ...r, body: { ...r.body, fit: 60 } }; };
    const { node } = engineFor(engine({ 'look:tag_pattern': some }), <SiteScreen />);
    render(node);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: t.placeTags(60) }));
    const dialog = screen.getByRole('dialog');
    await user.selectOptions(within(dialog).getByRole('combobox'), 'drawing');
    expect(within(dialog).queryByRole('checkbox', { name: t.countCheck(60) })).toBeNull();
    expect(within(dialog).getByRole('button', { name: t.placeTags(60) })).toHaveProperty('disabled', false);
  });

  it('asks the person to check the count before placing more than confirm_tags at once', async () => {
    window.location.hash = '#/site?tab=tags';
    // 1,198 fit, confirm_tags is 100: one click must not place them all unseen.
    const many = (body: Record<string, unknown>) => { const r = byShow(body); return { ...r, body: { ...r.body, fit: 1198 } }; };
    const { node, fake } = engineFor(engine({ 'look:tag_pattern': many }), <SiteScreen />);
    render(node);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: t.placeTags(1198) }));
    const dialog = screen.getByRole('dialog');
    await user.selectOptions(within(dialog).getByRole('combobox'), 'drawing');
    const confirm = within(dialog).getByRole('button', { name: t.placeTags(1198) });
    expect(confirm).toHaveProperty('disabled', true);
    await user.click(within(dialog).getByRole('checkbox', { name: t.countCheck(1198) }));
    expect(confirm).toHaveProperty('disabled', false);
    await user.click(confirm);
    await waitFor(() => { expect(fake.calls.some((c) => c.path === '/v1/context/review')).toBe(true); });
  });

  it('opened from set-up, shows the step band and the way back to the steps', async () => {
    window.location.hash = '#/site?tab=tags&from=setup';
    const { node } = engineFor(engine(), <SiteScreen />);
    render(node);
    expect(await screen.findByText(t.band(4, 6, en.setup.step.tags))).toBeTruthy();
    expect(screen.getByRole('link', { name: t.footBack }).getAttribute('href')).toBe('#/setup?step=sources');
  });

  it('a card with more values than the setting shows the first ones, then Show all with a search inside the card', async () => {
    window.location.hash = '#/site?tab=tags';
    const areas = Array.from({ length: 20 }, (_, i) => ({ value: `A${String(i + 1).padStart(2, '0')}`, meaning: i === 17 ? 'Boiler house' : '', count: 20 - i, unit: null }));
    const base = view();
    const long = { ...base, positions: base.positions.map((p, i) => i === 1 ? { ...p, distinct: 20, values: areas } : p) };
    const { node } = engineFor(engine({ 'look:tag_pattern': ok(long) }), <SiteScreen />);
    render(node);
    await screen.findByText(t.pattern);
    fireEvent.click(screen.getByText(t.pattern));
    const card = (await screen.findByRole('group', { name: t.valuesOf(2) })).closest<HTMLElement>('.position-card');
    if (card === null) { throw new Error('no card'); }
    const inputs = () => within(card).queryAllByRole('textbox', { name: /^What A\d\d means$/ });
    expect(inputs()).toHaveLength(12);
    expect(within(card).queryByLabelText(t.findValue(2))).toBeNull();
    await userEvent.click(within(card).getByRole('button', { name: t.showAll(20) }));
    expect(inputs()).toHaveLength(20);
    await userEvent.type(within(card).getByLabelText(t.findValue(2)), 'boiler');
    expect(inputs().map((x) => x.getAttribute('aria-label'))).toEqual([t.meaningOf('A18')]);
    await userEvent.click(within(card).getByRole('button', { name: t.showFewer(12) }));
    expect(inputs()).toHaveLength(12);
  });

  it('says plainly when no names have come yet', async () => {
    window.location.hash = '#/site?tab=tags';
    const { node } = engineFor(engine({ 'look:tag_pattern': ok(view({ total: 0, waiting: 0, fit: 0, misfit: 0, positions: [], rows: { items: [], next: null }, listed: 0 })) }), <SiteScreen />);
    render(node);
    expect(await screen.findByText(t.none)).toBeTruthy();
  });
});
