import { expect, it, vi } from 'vitest';
import contract from '../../api/contract.json';
import { decode, machinesView } from '../../api/decode';
import { findMachinePage } from './Plant';

it('finds a machine beyond the first catalogue page', async () => {
  const view = decode(machinesView, contract.machines);
  const first = { ...view, page: { ...view.page, items: [], next: 'more' } };
  const last = { ...view, page: { ...view.page, next: null } };
  const machine = last.page.items[0];
  if (machine === undefined) { throw new Error('Machine fixture is missing'); }
  const load = vi.fn((cursor: string | null) => Promise.resolve(cursor === null ? first : last));
  expect((await findMachinePage(load, null, machine.node.label)).page.items).toEqual([machine]);
  expect(load.mock.calls).toEqual([[null], ['more']]);
});
