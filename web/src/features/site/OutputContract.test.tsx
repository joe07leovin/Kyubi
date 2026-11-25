import type React from 'react';
import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Arrived, ContractMap } from './OutputContract';
import type { OutputContractView } from '../../api/types';
import { engineFor } from '../../test/fakeEngine';

const withEngine = (node: React.ReactNode) => engineFor({}, node).node;

const view: OutputContractView = {
  output: 'example-db',
  contract: { cite: 'example-db@2', base: 'postgres-context@1', digest: 'ab'.repeat(32), losses: ['relationship'], lines: [{ part: 'value', field: 'reading.value', by: 'proposed' }] },
  fit: { state: 'loses', parts: ['relationship'] },
  proposal: null,
  paused: 'contract broken: `reading.unit` is gone',
  parts: [{ name: 'value', group: 'reading' }, { name: 'unit', group: 'reading' }],
  fields: [{ name: 'reading.value', kind: 'number', required: true }, { name: 'reading.unit', kind: 'text', required: false }],
};

describe('ContractMap', () => {
  it('shows both sides of the map, the fit, the pause and a line', () => {
    render(withEngine(<ContractMap view={view} reload={() => undefined} />));
    expect(screen.getByText('Loses: relationship. Signed with the loss recorded.')).toBeTruthy();
    expect(screen.getByRole('status').textContent).toContain('contract broken');
    expect(screen.getByText('Contract example-db@2')).toBeTruthy();
    const rows = screen.getAllByRole('row');
    // A head row and one per output field.
    expect(rows).toHaveLength(3);
    expect(rows[1]?.getAttribute('data-mapped')).toBe('yes');
    expect(rows[2]?.getAttribute('data-mapped')).toBe('no');
  });

  it('offers to save a line only once it is changed', async () => {
    render(withEngine(<ContractMap view={view} reload={() => undefined} />));
    expect(screen.queryByRole('button', { name: 'Save the line' })).toBeNull();
    const [, second] = screen.getAllByRole('combobox');
    if (second === undefined) {
      throw new Error('two fields, two pickers');
    }
    await userEvent.selectOptions(second, 'unit');
    expect(screen.getByRole('button', { name: 'Save the line' })).toBeTruthy();
  });

  it('says plainly when no contract is signed yet', () => {
    render(withEngine(<ContractMap view={{ ...view, contract: null, paused: null, fit: { state: 'unknown' } }} reload={() => undefined} />));
    expect(screen.getByText(/No contract is signed for this output yet/)).toBeTruthy();
  });
});

describe('Arrived', () => {
  it('reads what arrived only on request, newest first, then the older page', async () => {
    const pages: Record<string, unknown> = {
      first: { output: 'example-db', items: [{ place: 'example_readings', text: '{"position":2}' }], next: '1', unavailable: null },
      older: { output: 'example-db', items: [{ place: 'example_readings', text: '{"position":1}' }], next: null, unavailable: null },
    };
    const { fake, node } = engineFor({
      'look:output_arrived': (body) => ({ status: 200, body: body.after === '1' ? pages.older : pages.first }),
    }, <Arrived output="example-db" />);
    render(node);
    expect(fake.calls).toHaveLength(0);
    await userEvent.click(screen.getByRole('button', { name: 'Read what arrived' }));
    expect(await screen.findByText('{"position":2}')).toBeTruthy();
    await userEvent.click(screen.getByRole('button', { name: 'Older' }));
    expect(await screen.findByText('{"position":1}')).toBeTruthy();
    expect(screen.queryByRole('button', { name: 'Older' })).toBeNull();
  });

  it('says plainly why an output cannot be read back', async () => {
    const { node } = engineFor({
      'look:output_arrived': () => ({ status: 200, body: { output: 'example-uns', items: [], next: null, unavailable: 'an MQTT broker keeps no history to read back' } }),
    }, <Arrived output="example-uns" />);
    render(node);
    await userEvent.click(screen.getByRole('button', { name: 'Read what arrived' }));
    expect((await screen.findByRole('status')).textContent).toContain('no history');
  });
});
