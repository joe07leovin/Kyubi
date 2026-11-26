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
      { tag: plc('DB90.0'), name: 'FLOW_TOTAL_1', placed: false, fits: false, place: ['Dublin', 'Utilities', 'Flow meter 1', 'total'], why: 'rises only, resets daily', last: '8,214 m³', at_ms: 1 },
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
  it('says which levels are still needed and holds Place all until they are filled', async () => {
    window.location.hash = '#/site?tab=tags';
    const { node } = engineFor(engine({ 'look:tag_pattern': ok(view({ missing: [{ column: 'unit', header: 'Process unit' }] })) }), <SiteScreen />);
    render(node);
    expect(await screen.findByText(t.missingLevels(['Process unit']))).toBeTruthy();
    expect(screen.getByRole('button', { name: t.placeAll(2) })).toHaveProperty('disabled', true);
  });

  it('shows one card per position with each value, its meaning and count or unit, and the tags with their places', async () => {
    window.location.hash = '#/site?tab=tags';
    const { node } = engineFor(engine(), <SiteScreen />);
    const { container } = render(node);
    expect(await screen.findByText(t.pattern)).toBeTruthy();
    expect(screen.getByText('DUB-PK2-P101-SPD', { selector: '.lead .mono' })).toBeTruthy();
    expect(screen.getByLabelText<HTMLSelectElement>(t.positionIs(3)).value).toBe('equipment');
    expect(screen.getByText('P', { selector: '.position-value > .truncate' }).getAttribute('title')).toBe('P');
    expect(screen.queryByText('P…')).toBeNull();
    expect(screen.getByText(t.typed(3, 186))).toBeTruthy();
    expect(screen.getByLabelText<HTMLInputElement>(t.meaningOf('PK2')).value).toBe('Packing 2');
    expect(screen.getByText('rpm')).toBeTruthy();
    expect(screen.getByText(t.proposed('the last part of every name: what is measured', 'high'))).toBeTruthy();
    // One line under its value: the text whole on hover, the line saying why.
    const measured = screen.getByText(t.measureOf('speed', 'rpm'));
    expect(measured.getAttribute('title')).toBe('speed, rpm');
    expect(measured.closest('.position-measure')?.getAttribute('title')).toBe('the dictionary reads speed in SPD');
    expect(screen.getByText(t.fit(2))).toBeTruthy();
    expect(screen.getByText(t.misfit(1))).toBeTruthy();
    expect(screen.getByText('Dublin › Packing 2 › Pump 101 › speed')).toBeTruthy();
    expectAccessible(container);
  });

  it('shows the machine kinds found in the names once a source is connected', async () => {
    window.location.hash = '#/site?tab=tags';
    const { node } = engineFor(engine(), <SiteScreen />);
    render(node);
    expect(await screen.findByText(t.kindsFound)).toBeTruthy();
    expect(screen.getByText(t.kindFound('Pump', 64))).toBeTruthy();
    expect(screen.getByText(t.kindFound('Valve', 81))).toBeTruthy();
  });

  it('says why Place all was refused, in the engine\'s own sentence', async () => {
    window.location.hash = '#/site?tab=tags';
    const said = 'A level every tag needs is empty: name a position as it, or give the site\'s value in set-up.';
    const { node } = engineFor(engine({ '/v1/context/review': () => ({ status: 400, body: { error: 'refused', code: 'required_level_empty', message: said } }) }), <SiteScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: t.placeAll(2) }));
    expect(await screen.findByText(said)).toBeTruthy();
    expect(screen.queryByText(en.refused.invalid_request)).toBeNull();
  });

  it('re-reads the pattern as a meaning is changed, and places all that fit as one change with undo', async () => {
    window.location.hash = '#/site?tab=tags';
    const { node, fake } = engineFor(engine(), <SiteScreen />);
    render(node);
    const user = userEvent.setup();
    const meaning = await screen.findByLabelText(t.meaningOf('P'));
    await user.clear(meaning);
    await user.type(meaning, 'Pump unit');
    await waitFor(() => {
      expect(fake.calls.filter((c) => c.body.operation === 'tag_pattern').at(-1)?.body).toMatchObject({ pattern: { positions: [{}, {}, { meanings: { P: 'Pump unit' } }, {}] } });
    }, { timeout: 2000 });
    fireEvent.click(screen.getByRole('button', { name: t.placeAll(2) }));
    await waitFor(() => { expect(fake.calls.find((c) => c.path === '/v1/context/apply')).toBeTruthy(); });
    expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body).toMatchObject({
      edit: { edit: 'place', tags: [], count: 2, digest: 'f1'.repeat(32), cells: {}, evidence: 'drawing', pattern: { positions: [{}, {}, { meanings: { P: 'Pump unit' } }, {}] } },
    });
    expect(await screen.findByText(t.placed(2))).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: t.undo }));
    await waitFor(() => {
      expect(fake.calls.filter((c) => c.path === '/v1/context/review').at(-1)?.body.edit).toEqual({ edit: 'unplace', tags: [plc('DB10.0'), plc('DB10.1')] });
    });
    expect(await screen.findByText(t.undone(2))).toBeTruthy();
  });

  it('says how many were placed from the first moment, never "0 placed" while the list is read again', async () => {
    window.location.hash = '#/site?tab=tags';
    // Once placed, the list is slow to come back: the line must already say how many.
    let applied = false;
    const routes = engine();
    const list = routes['look:tag_pattern'];
    const { node } = engineFor({
      ...routes,
      '/v1/context/apply': () => { applied = true; return { status: 200, body: { id: 'change-1' } }; },
      'look:tag_pattern': (body) => (applied ? 'hang' : list(body)),
    }, <SiteScreen />);
    const { container } = render(node);
    const place = await screen.findByRole('button', { name: t.placeAll(2) });
    // Every text the status line shows, from the press to the end.
    const shown: string[] = [];
    const watch = new MutationObserver(() => {
      const said = container.querySelector('.said')?.textContent ?? '';
      if (said !== '') { shown.push(said); }
    });
    watch.observe(container, { subtree: true, childList: true, characterData: true });
    fireEvent.click(place);
    expect(await screen.findByText(t.placed(2))).toBeTruthy();
    watch.disconnect();
    expect(shown.some((said) => said.includes(t.placed(0))), shown.join(' | ')).toBe(false);
  });

  it('keeps the pattern and leaves placement available when a fitting page fails', async () => {
    window.location.hash = '#/site?tab=tags';
    const { node, fake } = engineFor(engine({
      'look:tag_pattern': (body: Record<string, unknown>) => {
        if (body.show !== 'fit') { return byShow(body); }
        return body.after === null
          ? { status: 200, body: view({ rows: { items: view().rows.items.slice(0, 1), next: 'second-page' } }) }
          : { status: 503, body: { error: 'unavailable' } };
      },
    }), <SiteScreen />);
    render(node);
    const place = await screen.findByRole('button', { name: t.placeAll(2) });
    fireEvent.click(place);
    expect(await screen.findByText(en.refused.unavailable)).toBeTruthy();
    expect(place).toHaveProperty('disabled', false);
    expect(screen.getByLabelText(t.meaningOf('PK2'))).toHaveProperty('value', 'Packing 2');
    expect(fake.calls.find((call) => call.path === '/v1/context/apply')).toBeUndefined();
  });

  it('places selected tags, or one place chosen for them, with the digest of exactly those tags', async () => {
    window.location.hash = '#/site?tab=tags';
    const { node, fake } = engineFor(engine(), <SiteScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('checkbox', { name: t.select('FLOW_TOTAL_1') }));
    expect(screen.getByText(t.selectionScope(1, 0))).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: t.changePlace }));
    const dialog = screen.getByRole('dialog');
    await userEvent.setup().type(within(dialog).getByLabelText('Area'), 'Utilities');
    fireEvent.click(within(dialog).getByRole('button', { name: t.changeApply }));
    await waitFor(() => { expect(fake.calls.find((c) => c.path === '/v1/context/review')).toBeTruthy(); });
    expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body).toMatchObject({
      edit: { edit: 'place', tags: [plc('DB90.0')], count: 1, cells: { area: 'Utilities' }, digest: await tagDigest([plc('DB90.0')]) },
    });
  });

  it('asks to say a level before placing, and shows Review for the tags that do not fit', async () => {
    window.location.hash = '#/site?tab=tags';
    const unnamed = { ...pattern, positions: pattern.positions.map((p) => ({ ...p, role: '' })) };
    const { node } = engineFor(engine({ 'look:tag_pattern': ok(view({ pattern: unnamed })) }), <SiteScreen />);
    render(node);
    expect(await screen.findByText(t.noLevel)).toBeTruthy();
    expect(screen.getByRole('button', { name: t.placeAll(2) }).hasAttribute('disabled')).toBe(true);
    fireEvent.click(screen.getByRole('button', { name: t.review(1) }));
    expect(window.location.hash).toContain('show=misfit');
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
