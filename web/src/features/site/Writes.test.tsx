import { fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { engineFor, ok, refuse } from '../../test/fakeEngine';
import { Writes } from './Writes';

const w = en.writes;
const point = { alias: 'speed', source: 'pump-1', address: 'speed-sp', minimum: 0, maximum: 100, max_step: 10, ttl_ms: 60000, business: false };
const view = { points: [point], approvers: 1, waiting: [], last: [], not_kept: 0, policy: 'policy', you_request: true, you_approve: false };
const reviewed = ok({ state: 'ready', value: { digest: 'review', expires_at_ms: 10, approval_required: false, command_id: 'request-42' } });

afterEach(() => { window.location.hash = ''; });

async function submit() {
  const value = await screen.findByLabelText(w.value(point.alias));
  const reason = screen.getByLabelText(w.reason);
  const user = userEvent.setup();
  await user.type(value, '42');
  await user.type(reason, 'Next batch');
  await user.click(screen.getByRole('button', { name: w.send }));
  return { value, reason };
}

it('retains the intent when the gateway definitely refuses the review', async () => {
  const { node, fake } = engineFor({ 'look:writes': ok(view), '/v1/writes/review': refuse(409, 'conflict') }, <Writes />);
  render(node);
  const { value, reason } = await submit();
  await screen.findByText(en.refused.conflict);
  expect(value).toHaveProperty('value', '42');
  expect(reason).toHaveProperty('value', 'Next batch');
  expect(fake.calls.some((call) => call.path === '/v1/writes/apply')).toBe(false);
});

it('reconciles an ambiguous handoff by reading the same request receipt without resubmitting', async () => {
  let recorded = false;
  const step = { at_ms: 10, actor: 'ann', value: null, evidence: 'write #10' };
  const last = {
    id: 'request-42', source: point.source, address: point.address, value: 42, outcome: 'confirmed', at_ms: 15,
    receipt: { requested: step, expires_ms: 30, approved: { ...step, actor: 'bea' }, attempted: { ...step, actor: null }, before: { ...step, actor: null, value: 40 }, readback: { ...step, actor: null, at_ms: 14, value: 42, evidence: 'raw #14' }, evidence: 'write #15' },
  };
  const { node, fake } = engineFor({
    'look:writes': () => ({ status: 200, body: { ...view, last: recorded ? [last] : [] } }),
    '/v1/writes/review': reviewed,
    '/v1/writes/apply': () => 'unreachable',
  }, <Writes />);
  render(node);
  const { value } = await submit();
  await screen.findByText(w.unknown('request-42'));
  expect(value).toHaveProperty('value', '42');
  expect(screen.getByRole('button', { name: w.send })).toHaveProperty('disabled', true);
  recorded = true;
  fireEvent.click(screen.getByRole('button', { name: w.reconcile }));
  await screen.findByText(w.handed);
  expect(fake.calls.filter((call) => call.path === '/v1/writes/apply')).toHaveLength(1);
  window.location.hash = '#/site?tab=writes&write=request-42';
  const receipt = await screen.findByRole('region', { name: w.requestId('request-42') });
  expect(within(receipt).getByText(w.readback)).toBeTruthy();
  expect(within(receipt).getByText('raw #14')).toBeTruthy();
  expect(within(receipt).getByText('write #15')).toBeTruthy();
});
it('opens the acknowledged receipt while the refreshed write view has no sealed row yet', async () => {
  const { node } = engineFor({
    'look:writes': ok(view),
    '/v1/writes/review': reviewed,
    '/v1/writes/apply': ok({ id: 'change-1' }),
    '/v1/jobs/progress': ok({ state: 'complete', result: null }),
  }, <Writes />);
  render(node);
  await submit();
  const receipt = await screen.findByRole('region', { name: w.requestId('request-42') });
  expect(within(receipt).getByText(w.receiptRefreshing)).toBeTruthy();
});
