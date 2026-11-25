import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import type { SetupDraftView, SourceContractView } from '../../api/types';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, type Handler } from '../../test/fakeEngine';
import { AT } from '../../test/samples';
import { SourceMap } from './SourceMap';

const m = en.map;
const sm = en.map.source;
const contract = { cite: 'example-plc@1', base: 'source-example-plc@1', digest: 'ef'.repeat(32), losses: [], lines: [{ part: 'machine', field: 'device', by: 'alice' }, { part: 'signal', field: 'tag', by: 'proposed' }], tables: [] };
const view: SourceContractView = {
  source: 'example-plc',
  verdict: { state: 'some_wait', waiting: 1 },
  rows: [
    { group: 'tree', part: 'machine', field: 'device', example: 'P-101', names: 1, decided: true },
    { group: 'tree', part: 'area', field: null, example: null, names: 0, decided: false },
    { group: 'reading', part: 'signal', field: 'tag', example: 'speed', names: 0, decided: false },
  ],
  contract,
  proposal: null,
  fields: [{ name: 'device', kind: 'text', required: false, object: null, guess: null }, { name: 'line', kind: 'text', required: false, object: null, guess: null }, { name: 'tag', kind: 'text', required: false, object: null, guess: null }],
  parts: [{ name: 'machine', group: 'tree', kind: 'text' }, { name: 'area', group: 'tree', kind: 'text' }, { name: 'signal', group: 'reading', kind: 'text' }, { name: 'value', group: 'reading', kind: 'number' }],
  placed: 41,
  kept: 1,
  broken: [{ name: 'G/N/D8/speed', why: 'contract broken: `G/N/D8/speed`: device `D8` is not in the contract' }],
  broken_total: 1,
};
const draft: SetupDraftView = { view: 'draft-1', draft: { site_name: 'Cork', schema: null, site_levels: {}, template: null, stack: [], sources: [], outputs: [], parts: {}, signed: null, changed: null } };
function routes(shown: SourceContractView = view): Record<string, Handler> {
  return {
    'look:source_contracts': ok({ sources: [shown] }),
    'look:source_came_in': ok({ source: 'example-plc', total: 2, unavailable: null, items: [
      { name: [{ text: 'G', field: 'line' }, { text: '/', field: null }, { text: 'P-101', field: 'device' }, { text: '/', field: null }, { text: 'speed', field: 'tag' }], value: '1482', unit: 'rpm', quality: 'good', at_ms: AT },
      { name: [{ text: 'odd name', field: null }], value: '7', unit: null, quality: 'good', at_ms: AT },
    ] }),
    'look:setup_draft': ok(draft),
    '/v1/set-up/review': ok({ state: 'ready', value: { digest: 'cd'.repeat(32), expires_at_ms: AT, approval_required: false } }),
    '/v1/set-up/apply': ok({ id: 'change-1' }),
    '/v1/jobs/progress': ok({ state: 'complete', result: null }),
  };
}
const row = (key: string) => {
  const found = document.querySelector<HTMLElement>(`.map-row[data-field="${key}"]`);
  if (found === null) { throw new Error(`no row ${key}`); }
  return found;
};

describe('SourceMap', () => {
  it('reads with the source field on the left, the central part on the right, and lists what waits', async () => {
    const { node } = engineFor(routes(), <SourceMap source="example-plc" />);
    render(node);
    expect(await screen.findByRole('heading', { name: sm.group('tree') })).toBeTruthy();
    expect(row('tree:machine').textContent).toContain('Device');
    expect(row('tree:machine').textContent).toContain(m.part('machine'));
    expect(row('tree:machine').textContent).toContain('P-101');
    expect(row('tree:area').textContent).toContain(m.nothing);
    // Only an undecided line is tinted, with why.
    expect(row('reading:signal').textContent).toContain(sm.guess);
    expect(row('tree:machine').textContent).not.toContain(sm.guess);
    expect(screen.getByText(sm.verdict.some_wait(1))).toBeTruthy();
    await userEvent.setup().click(screen.getByRole('button', { name: sm.waitingCount(1) }));
    expect(screen.getByText(/contract broken: `G\/N\/D8\/speed`/u)).toBeTruthy();
    expect(screen.getByText(sm.placed(41, 1))).toBeTruthy();
    expectAccessible(document.body);
  });

  it('changes where a field goes from the keyboard, as one line through the engine', async () => {
    const user = userEvent.setup();
    const { fake, node } = engineFor(routes(), <SourceMap source="example-plc" />);
    render(node);
    await screen.findByRole('heading', { name: sm.group('tree') });
    act(() => { row('reading:signal').focus(); });
    await user.keyboard('{Enter}');
    expect(row('reading:signal').getAttribute('aria-expanded')).toBe('true');
    expect(document.activeElement?.getAttribute('data-part')).toBe('signal');
    await user.keyboard('{Escape}');
    expect(document.activeElement).toBe(row('reading:signal'));
    // An empty part takes a field the contract does not read yet.
    await user.click(row('tree:area'));
    expect(screen.getAllByRole('option').map((o) => o.getAttribute('data-part'))).toEqual(['line']);
    await user.keyboard('{Enter}');
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/set-up/review')?.body.edit).toEqual({ edit: 'source_contract_line', source: 'example-plc', field: 'line', part: 'area' });
    });
  });

  it('signs a proposal by its digest; before that the lines cannot be changed here', async () => {
    const user = userEvent.setup();
    const proposal = { ...contract, cite: 'example-plc@1', digest: '12'.repeat(32) };
    const { fake, node } = engineFor(routes({ ...view, verdict: { state: 'not_signed' }, contract: null, proposal }), <SourceMap source="example-plc" />);
    render(node);
    expect(await screen.findByText(sm.signFirst)).toBeTruthy();
    expect(row('tree:machine').getAttribute('role')).toBeNull();
    await user.click(screen.getByRole('button', { name: m.sign }));
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/set-up/review')?.body.edit).toEqual({ edit: 'source_contract_proposal', source: 'example-plc', digest: '12'.repeat(32) });
    });
  });

  it('shows what came in as received, marking the part the selected line reads', async () => {
    const user = userEvent.setup();
    const { fake, node } = engineFor(routes(), <SourceMap source="example-plc" />);
    render(node);
    expect(await screen.findByText('P-101')).toBeTruthy();
    expect(fake.calls.some((c) => c.body.operation === 'source_came_in' && c.body.source === 'example-plc')).toBe(true);
    expect(screen.getByText(sm.cameInFrom)).toBeTruthy();
    expect(screen.getByText('odd name')).toBeTruthy();
    expect(document.querySelector('.payload-on')).toBeNull();
    // Selecting the device line marks the device part of each name, and only that.
    await user.click(row('tree:machine'));
    await waitFor(() => { expect(document.querySelector('.payload-on')?.textContent).toBe('P-101'); });
    expect(document.querySelectorAll('.payload-on')).toHaveLength(1);
    expect(screen.getByText(sm.cameInFoot(2, 2))).toBeTruthy();
    expectAccessible(document.body);
  });

  it('moves a filled part to another field in one pick: both lines, one change', async () => {
    const user = userEvent.setup();
    const { fake, node } = engineFor(routes(), <SourceMap source="example-plc" />);
    render(node);
    await screen.findByRole('heading', { name: sm.group('tree') });
    await user.click(row('tree:machine'));
    const move = screen.getByRole('option', { name: sm.moveTo('Line') });
    await user.click(move);
    await waitFor(() => {
      expect(fake.calls.filter((c) => c.path === '/v1/set-up/review').map((c) => c.body.edit)).toEqual([
        { edit: 'source_contract_lines', source: 'example-plc', lines: [{ field: 'line', part: 'machine' }, { field: 'device', part: null }] },
      ]);
    });
    // One review, one apply: a single version.
    await waitFor(() => { expect(fake.calls.filter((c) => c.path === '/v1/set-up/apply')).toHaveLength(1); });
  });
});
