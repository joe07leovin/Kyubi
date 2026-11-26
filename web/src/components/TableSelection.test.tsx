import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { Table } from './Table';

it('marks a visible subset mixed and preserves hidden selection when toggling the page', async () => {
  const change = vi.fn();
  const props = { caption: 'Tags', rows: ['a', 'b'], rowKey: (row: string) => row,
    columns: [{ key: 'name', header: 'Name', cell: (row: string) => row }] };
  const select = { label: (row: string) => row, allLabel: 'Select visible', onChange: change };
  const { rerender } = render(<Table {...props} select={{ ...select, selected: new Set(['a', 'hidden']) }} />);
  const header = screen.getByRole('checkbox', { name: 'Select visible' });
  expect(header).toHaveProperty('indeterminate', true);
  await userEvent.click(header);
  expect(change).toHaveBeenLastCalledWith(new Set(['a', 'b', 'hidden']));
  rerender(<Table {...props} select={{ ...select, selected: new Set(['a', 'b', 'hidden']) }} />);
  expect(header).toHaveProperty('checked', true);
  await userEvent.click(header);
  expect(change).toHaveBeenLastCalledWith(new Set(['hidden']));
});
