import type React from 'react';
import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ContractMap } from './OutputContract';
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
