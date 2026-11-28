import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { en } from '../strings/en';
import { DecisionAnswer } from './DecisionAnswer';

const t = en.decisionAnswer;
it('submits supported answers with reason IDs, optional notes and referrals', async () => {
  const answer = vi.fn();
  const user = userEvent.setup();
  render(<DecisionAnswer choices={['yes', 'no', 'instead', 'not_sure']} reasons={['wrong_direction']} onAnswer={answer} />);
  const click = (name: string) => user.click(screen.getByRole('button', { name }));
  await click(t.choices.yes);
  expect(answer).toHaveBeenLastCalledWith({ answer: 'yes' });
  await click(t.choices.no);
  expect(screen.getByRole('button', { name: t.send })).toHaveProperty('disabled', true);
  await user.selectOptions(screen.getByRole('combobox'), 'wrong_direction');
  await click(t.send);
  expect(answer).toHaveBeenLastCalledWith({ answer: 'no', reason: 'wrong_direction', note: null });
  await click(t.choices.instead);
  await user.type(screen.getByLabelText(t.value), 'Pump outlet');
  await user.type(screen.getByLabelText(t.note), 'Checked drawing');
  await click(t.send);
  expect(answer).toHaveBeenLastCalledWith({ answer: 'instead', value: 'Pump outlet', reason: 'wrong_direction', note: 'Checked drawing' });
  await click(t.choices.not_sure);
  await user.type(screen.getByLabelText(t.to), 'Maintenance');
  await click(t.send);
  expect(answer).toHaveBeenLastCalledWith({ answer: 'not_sure', to: 'Maintenance' });
});
it('only offers choices the proposer supports and disables them during submission', () => {
  render(<DecisionAnswer choices={['no']} reasons={['other']} onAnswer={vi.fn()} busy />);
  expect(screen.queryByRole('button', { name: t.choices.yes })).toBeNull();
  expect(screen.getByRole('button', { name: t.choices.no })).toHaveProperty('disabled', true);
});
