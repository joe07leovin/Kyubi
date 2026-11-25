import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { OutputContractView, OutputPreviewView, SetupDraftView } from '../../api/types';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, type Handler } from '../../test/fakeEngine';
import { AT } from '../../test/samples';
import { OutputMap, fieldWords } from './OutputMap';

const m = en.map;
const view: OutputContractView = {
  output: 'example-db',
  contract: { cite: 'example-db@2', base: 'postgres-context@1', digest: 'ab'.repeat(32), losses: [], lines: [
    { part: 'value', field: 'reading.value', by: 'proposed' },
    { part: 'time', field: 'reading.time', by: 'proposed' },
    { part: 'area', field: 'area.name', by: 'proposed' },
  ], tables: [{ role: 'part.current', name: 'parts_current_1a2b3c4d', by: 'proposed', why: 'parts_current is already used by archive-db in the same database' }] },
  fit: { state: 'loses', parts: ['relationship'] },
  proposal: null,
  paused: null,
  parts: [{ name: 'value', group: 'reading', kind: 'number' }, { name: 'time', group: 'reading', kind: 'time' }, { name: 'area', group: 'tree', kind: 'text' }, { name: 'machine', group: 'tree', kind: 'text' }],
  fields: [
    { name: 'reading.value', kind: 'number', required: false, object: 'reading', guess: null },
    { name: 'reading.time', kind: 'time', required: true, object: 'reading', guess: null },
    { name: 'area.name', kind: 'text', required: false, object: 'area', guess: 'no table is called area; matched by meaning' },
  ],
  objects: [{ name: 'reading', title: 'Readings', each: 'reading', note: null }, { name: 'area', title: 'Areas', each: 'area', note: null }],
  schema: 'PostgreSQL context tables',
  template: null,
};
/** What the output's code would render: one row, each value marked with its field. */
function rendered(lines: readonly { readonly part: string; readonly field: string }[]): OutputPreviewView {
  const values: Readonly<Record<string, string>> = { value: '6.42', time: '2026-11-25T10:42:07Z', area: 'GAA3', machine: 'TAC1' };
  return {
    output: 'example-db',
    fit: lines.some((l) => l.field === 'reading.time') ? { state: 'loses', parts: ['relationship'] } : { state: 'cant_take', why: 'needs reading.time; none mapped' },
    items: [{ place: 'INSERT INTO points_history', pieces: [{ text: 'position = 7\n', field: null, value: null }, ...lines.map((l) => ({ text: `${l.field} = ${values[l.part] ?? ''}\n`, field: l.field, value: values[l.part] ?? null }))] }],
    more: 2,
    at_ms: AT,
    unavailable: null,
  };
}
/** The lines a preview was asked for. */
function linesOf(body: Record<string, unknown>): { readonly part: string; readonly field: string }[] {
  const asked: unknown = body.lines;
  if (!Array.isArray(asked)) { return []; }
  return asked.flatMap((l: unknown) => (typeof l === 'object' && l !== null && 'part' in l && 'field' in l && typeof l.part === 'string' && typeof l.field === 'string' ? [{ part: l.part, field: l.field }] : []));
}
const draft: SetupDraftView = { view: 'draft-1', draft: { site_name: 'Cork', schema: null, site_levels: {}, template: null, stack: [], sources: [], outputs: [], parts: {}, signed: null, changed: null } };
function routes(extra: Record<string, Handler> = {}): Record<string, Handler> {
  return {
    'look:output_contracts': ok({ outputs: [view] }),
    'look:output_preview': (body) => ({ status: 200, body: rendered(linesOf(body)) }),
    'look:output_arrived': ok({ output: 'example-db', items: [{ place: 'points_history', text: '{"value":6.4}' }], next: null, unavailable: null }),
    'look:setup_draft': ok(draft),
    '/v1/set-up/review': ok({ state: 'ready', value: { digest: 'cd'.repeat(32), expires_at_ms: AT, approval_required: false } }),
    '/v1/set-up/apply': ok({ id: 'change-1' }),
    '/v1/jobs/progress': ok({ state: 'complete', result: null }),
    ...extra,
  };
}
const row = (field: string) => {
  const found = document.querySelector<HTMLElement>(`.map-row[data-field="${field}"]`);
  if (found === null) { throw new Error(`no row ${field}`); }
  return found;
};

describe('fieldWords', () => {
  it('reads a field name in words', () => {
    expect(fieldWords('Equipment.LastValueTime')).toBe('Last value time');
    expect(fieldWords('machine.parent_id')).toBe('Parent id');
    expect(fieldWords('domain:BuildingEquipment')).toBe('Building equipment');
  });
});

describe('OutputMap', () => {
  it('reads from the target side: groups, sentences, examples from the engine, one verdict, the guess tinted', async () => {
    const { node } = engineFor(routes(), <OutputMap output="example-db" />);
    render(node);
    expect(await screen.findByRole('heading', { name: m.title('example-db') })).toBeTruthy();
    expect(await screen.findByRole('heading', { name: 'Readings' })).toBeTruthy();
    expect(screen.getByText(m.each('reading'))).toBeTruthy();
    await waitFor(() => { expect(row('area.name').textContent).toContain('GAA3'); });
    expect(row('reading.value').textContent).toContain(m.part('value'));
    expect(row('reading.time').textContent).toContain(m.needed);
    expect(row('area.name').textContent).toContain('matched by meaning');
    expect(row('reading.value').textContent).not.toContain(m.guess);
    expect(screen.getByText(m.guesses(1))).toBeTruthy();
    expect(screen.getByText(m.verdict.loses('relations'))).toBeTruthy();
    expect(screen.getByText(/Not sent:/u).parentElement?.textContent).toContain('relations');
    expect(screen.getByText(m.clash('parts_current is already used by archive-db in the same database'))).toBeTruthy();
    // Will send: built by the engine, bounded, with the rest counted.
    expect(screen.getByText(m.payload.foot(1, 2))).toBeTruthy();
    expectAccessible(document.body);
  });

  it('opens the picker inline under the row and walks it with the keyboard; the payload follows', async () => {
    const user = userEvent.setup();
    const { fake, node } = engineFor(routes(), <OutputMap output="example-db" />);
    render(node);
    await waitFor(() => { expect(row('area.name').textContent).toContain('GAA3'); });
    act(() => { row('area.name').focus(); });
    await user.keyboard('{Enter}');
    expect(row('area.name').getAttribute('aria-expanded')).toBe('true');
    const list = screen.getByRole('listbox', { name: m.pick('Name') });
    // Inline: the listbox sits in the row's own block, before the next row.
    expect(row('area.name').parentElement?.contains(list)).toBe(true);
    expect(document.activeElement?.getAttribute('data-part')).toBe('area');
    // Only parts of the field's type are offered; a field that may be empty offers nothing.
    expect(within(list).getAllByRole('option').map((o) => o.textContent)).toEqual([`${m.part('area')}GAA3`, m.part('machine'), m.none]);
    await user.keyboard('{ArrowDown}');
    expect(document.activeElement?.getAttribute('data-part')).toBe('machine');
    // The engine renders the tried choice; its piece is the one marked.
    await waitFor(() => { expect(fake.calls.some((c) => linesOf(c.body).some((l) => l.field === 'area.name' && l.part === 'machine'))).toBe(true); });
    await waitFor(() => { expect(document.querySelector('.payload-on')?.textContent).toBe('area.name = TAC1\n'); });
    // The row still says what fills it and its own example: a tried choice's value never
    // stands beside the part the row shows (each row's example belongs to its own part).
    expect(row('area.name').textContent).toContain(m.part('area'));
    expect(row('area.name').textContent).toContain('GAA3');
    expect(row('area.name').textContent).not.toContain('TAC1');
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('listbox')).toBeNull();
    expect(document.activeElement).toBe(row('area.name'));
    expect(row('area.name').getAttribute('aria-expanded')).toBe('false');
    // Enter picks: the line is yours, no longer a guess, and the contract is not signed.
    await user.keyboard('{Enter}{ArrowDown}{Enter}');
    // Picked: until the engine has rendered the new part, the row shows no example at all,
    // never the old part's.
    expect(row('area.name').textContent).not.toContain('GAA3');
    expect(row('area.name').textContent).toContain(m.yours);
    expect(row('area.name').textContent).not.toContain('matched by meaning');
    expect(document.activeElement).toBe(row('area.name'));
    expect(screen.getByText(/example-db@3/u)).toBeTruthy();
    // Picked, the row's example is the new part's.
    await waitFor(() => { expect(row('area.name').textContent).toContain('TAC1'); });
  });

  it('closes on a click outside, and Sign sends every changed line at once', async () => {
    const user = userEvent.setup();
    const { fake, node } = engineFor(routes(), <OutputMap output="example-db" />);
    render(node);
    await waitFor(() => { expect(row('area.name').textContent).toContain('GAA3'); });
    const sign = screen.getByRole('button', { name: m.sign });
    expect(sign.hasAttribute('disabled')).toBe(true);
    await user.click(row('reading.value'));
    expect(screen.getByRole('listbox')).toBeTruthy();
    await user.click(screen.getByRole('heading', { name: m.title('example-db') }));
    expect(screen.queryByRole('listbox')).toBeNull();
    await user.click(row('reading.value'));
    await user.click(screen.getByRole('option', { name: m.none }));
    expect(row('reading.value').textContent).toContain(m.nothing);
    await user.click(sign);
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/set-up/review')?.body.edit).toEqual({ edit: 'contract_lines', output: 'example-db', lines: [{ field: 'reading.value', part: null }] });
    });
    // After signing, the panel shows what arrived.
    expect(await screen.findByText('{"value":6.4}')).toBeTruthy();
  });

  it('renames a table in place, and refuses nothing silently', async () => {
    const user = userEvent.setup();
    const { fake, node } = engineFor(routes(), <OutputMap output="example-db" />);
    render(node);
    const table = await waitFor(() => row('table:part.current'));
    await user.click(table);
    const field = screen.getByLabelText(m.tableName('part.current'));
    await user.clear(field);
    await user.type(field, 'plant_parts');
    await user.click(screen.getByRole('button', { name: m.rename }));
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/set-up/review')?.body.edit).toEqual({ edit: 'contract_table', output: 'example-db', table: 'part.current', name: 'plant_parts' });
    });
  });

  it('says plainly when the output cannot render what it will send', async () => {
    const { node } = engineFor(routes({ 'look:output_preview': ok({ output: 'example-db', fit: view.fit, items: [], more: 0, at_ms: null, unavailable: 'this output cannot show what it will send without sending it' }) }), <OutputMap output="example-db" />);
    render(node);
    expect(await screen.findByText('this output cannot show what it will send without sending it')).toBeTruthy();
    expect(row('area.name').textContent).not.toContain(m.eg);
  });

  it('pages through what arrived, older and back to newer, by the engine cursor', async () => {
    const user = userEvent.setup();
    const page = (after: unknown) => {
      const at = typeof after === 'string' ? Number(after) : 0;
      const items = [0, 1].map((i) => ({ place: 'readings', text: `{"position":${String(100 - at - i)}}` }));
      return { output: 'example-db', items, next: at < 4 ? String(at + 2) : null, unavailable: null };
    };
    const { fake, node } = engineFor(routes({ 'look:output_arrived': (body) => ({ status: 200, body: page(body.after) }) }), <OutputMap output="example-db" />);
    render(node);
    await user.click(await screen.findByRole('button', { name: m.payload.arrived }));
    expect(await screen.findByText('{"position":100}')).toBeTruthy();
    const pager = screen.getByRole('navigation', { name: m.payload.pages });
    const newer = within(pager).getByRole('button', { name: m.payload.newer });
    const older = within(pager).getByRole('button', { name: m.payload.older });
    expect(newer.hasAttribute('disabled')).toBe(true);
    await user.click(older);
    expect(await screen.findByText('{"position":98}')).toBeTruthy();
    expect(fake.calls.some((c) => c.body.operation === 'output_arrived' && c.body.after === '2')).toBe(true);
    await user.click(within(pager).getByRole('button', { name: m.payload.older }));
    expect(await screen.findByText('{"position":96}')).toBeTruthy();
    // The last page: no older one.
    await waitFor(() => { expect(within(pager).getByRole('button', { name: m.payload.older }).hasAttribute('disabled')).toBe(true); });
    await user.click(within(pager).getByRole('button', { name: m.payload.newer }));
    expect(await screen.findByText('{"position":98}')).toBeTruthy();
    expect(within(pager).getByText(m.payload.page(2, 2))).toBeTruthy();
    expectAccessible(document.body);
  });
});
