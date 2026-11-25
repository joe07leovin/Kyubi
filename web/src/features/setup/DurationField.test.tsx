import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import type { SetupField } from '../../api/types';
import { en } from '../../strings/en';
import { DurationField, durationMillis } from './ConnectionStep';

const field: SetupField = { id: 'delay', label: 'Poll delay', help: '', required: true, essential: null, max_bytes: 64,
  default: '1000', draft: null, kind: { type: 'unsigned', unit: 'ms', min: 1, max: 5000 } };

it('keeps decimal typing and pasting intact while previewing the effective milliseconds', async () => {
  const change = vi.fn();
  const invalid = vi.fn();
  const user = userEvent.setup();
  render(<DurationField id="delay" field={field} min={1} max={5000} value="1000" onChange={change} onInvalid={invalid} />);
  const input = screen.getByRole('textbox', { name: field.label });
  await user.clear(input);
  await user.type(input, '1.');
  expect(input).toHaveProperty('value', '1.');
  await user.type(input, '5');
  expect(change).toHaveBeenLastCalledWith('1500');
  await user.selectOptions(screen.getByRole('combobox', { name: en.setup.unitOf(field.label) }), 'ms');
  expect(input).toHaveProperty('value', '1500');
  await user.clear(input);
  await user.paste('not a duration');
  expect(invalid).toHaveBeenLastCalledWith(true);
  await user.clear(input);
  await user.paste('2500');
  expect(change).toHaveBeenLastCalledWith('2500');
  expect(durationMillis('.001', 1000, 1, 5000)).toBe(1);
  expect(durationMillis('5', 1000, 1, 5000)).toBe(5000);
  expect(durationMillis('5.001', 1000, 1, 5000)).toBeNull();
});
