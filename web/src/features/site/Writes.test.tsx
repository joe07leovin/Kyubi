import { fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { en } from '../../strings/en';
import { engineFor, ok, refuse } from '../../test/fakeEngine';
import { Writes } from './Writes';
import contract from '../../api/contract.json';

const w = en.writes;
const point = { alias: 'speed', source: 'pump-1', address: 'speed-sp', minimum: 0, maximum: 100, max_step: 10, ttl_ms: 60000, business: false, unit: null };
const view = { points: [point], approvers: 1, waiting: [], last: [], not_kept: 0, policy: 'policy', you_request: true, you_approve: false, approvals: null };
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

describe('a write signed with the person\'s security key', () => {
  const waiting = { id: 'w-3', source: point.source, address: point.address, value: -5.5, by: 'consumer-a', at_ms: 1, expires_ms: 2, reason: 'slow down', fields: [], signed_by: [], unit: 'rpm' };
  const approver = { ...view, you_request: false, you_approve: true, waiting: [waiting] };
  const signing = (site: string) => ({
    challenge: 'AAECAw', site, keys: ['Y3JlZA'], register: null, digest: 'ab'.repeat(32),
    what: { kind: 'write', action: 'approve', id: 'w-1', point: 'speed', encoding: 'f32be', value: -5.5, parameters: null, unit: 'rpm', by: 'consumer-a', issued_at_ms: 1, expires_at_ms: 2, gateway_policy: '5e'.repeat(32), approval_policy: 'cd'.repeat(32) },
  });
  const signedReview = (site: string) => ok({ state: 'ready', value: { digest: 'review', expires_at_ms: 10, approval_required: false, command_id: 'w-3', signing: signing(site) } });
  const response = { authenticatorData: new Uint8Array([97]).buffer, clientDataJSON: new Uint8Array([99]).buffer, signature: new Uint8Array([115]).buffer };
  const get = vi.fn<(options: CredentialRequestOptions) => Promise<unknown>>();
  beforeEach(() => {
    get.mockReset().mockResolvedValue({ id: 'Y3JlZA', type: 'public-key', response });
    vi.stubGlobal('isSecureContext', true);
    vi.stubGlobal('PublicKeyCredential', function PublicKeyCredential() { /* the browser's class */ });
    Object.defineProperty(navigator, 'credentials', { configurable: true, value: { get, create: vi.fn() } });
  });
  afterEach(() => { vi.unstubAllGlobals(); });

  it('shows exactly what is signed, then hands the signature over with the approval', async () => {
    const { node, fake } = engineFor({
      'look:writes': ok(approver),
      '/v1/writes/review': signedReview(window.location.hostname),
      '/v1/writes/apply': ok({ id: 'change-1' }),
      '/v1/jobs/progress': ok({ state: 'complete', result: null }),
    }, <Writes />);
    render(node);
    await userEvent.click(await screen.findByRole('button', { name: w.approve }));
    const step = await screen.findByRole('region', { name: en.keys.signs });
    expect(within(step).getByText(en.keys.write('approve'))).toBeTruthy();
    expect(within(step).getByText(en.keys.valueWith(-5.5, 'rpm'))).toBeTruthy();
    expect(within(step).getByText('ab'.repeat(32))).toBeTruthy();
    expect(within(step).getByText(en.keys.honest)).toBeTruthy();
    expect(fake.calls.some((call) => call.path === '/v1/writes/apply')).toBe(false);
    await userEvent.click(within(step).getByRole('button', { name: en.keys.sign }));
    await screen.findByText(w.handed);
    const asked = get.mock.calls[0]?.[0];
    expect(asked?.publicKey?.userVerification).toBe('required');
    expect(asked?.publicKey?.rpId).toBe(window.location.hostname);
    const applied = fake.calls.find((call) => call.path === '/v1/writes/apply');
    expect(applied?.body).toEqual({ digest: 'review', approvals: [], signature: { kind: 'signed', credential: 'Y3JlZA', authenticator_data: 'YQ', client_data: 'Yw', signature: 'cw' } });
  });

  it('refuses to sign under another name than the site\'s, and says which name to open', async () => {
    const { node, fake } = engineFor({ 'look:writes': ok(approver), '/v1/writes/review': signedReview('kyubi.plant.example') }, <Writes />);
    render(node);
    await userEvent.click(await screen.findByRole('button', { name: w.approve }));
    const step = await screen.findByRole('region', { name: en.keys.signs });
    expect(within(step).getByRole('alert').textContent).toBe(en.keys.refusals.other_name('kyubi.plant.example'));
    expect(within(step).getByRole('button', { name: en.keys.sign })).toHaveProperty('disabled', true);
    expect(get).not.toHaveBeenCalled();
    await userEvent.click(within(step).getByRole('button', { name: en.keys.cancel }));
    expect(screen.queryByRole('region', { name: en.keys.signs })).toBeNull();
    expect(fake.calls.some((call) => call.path === '/v1/writes/apply')).toBe(false);
  });

  it('says a touch that did not sign, and sends nothing', async () => {
    get.mockReset().mockRejectedValue(new DOMException('timed out', 'NotAllowedError'));
    const { node, fake } = engineFor({ 'look:writes': ok(approver), '/v1/writes/review': signedReview(window.location.hostname) }, <Writes />);
    render(node);
    await userEvent.click(await screen.findByRole('button', { name: w.approve }));
    const step = await screen.findByRole('region', { name: en.keys.signs });
    await userEvent.click(within(step).getByRole('button', { name: en.keys.sign }));
    expect((await within(step).findByRole('alert')).textContent).toBe(en.keys.refusals.cancelled());
    expect(fake.calls.some((call) => call.path === '/v1/writes/apply')).toBe(false);
  });
});

describe('a point another writer moved', () => {
  const held = { point: 'speed', kyubi: 40, other: 55, unit: 'rpm', seen_at_ms: 1, source: 'source log record 12', held_at_ms: 2, hold: 'ab'.repeat(32), released_by: [], releases_needed: 2, you_release: true };
  const approvals = { ...contract.writes.approvals, digest: 'cd'.repeat(32) };
  const holding = { ...view, you_request: false, you_approve: true, approvals, holds: [held], points: [{ ...point, owner: 'kyubi', deadband: 0.5 }] };

  it('shows both values, when and where the other was read, and who released it so far', async () => {
    const { node } = engineFor({ 'look:writes': ok(holding) }, <Writes />);
    render(node);
    const panel = await screen.findByRole('region', { name: w.held });
    expect(within(panel).getByText(w.heldMeans)).toBeTruthy();
    expect(within(panel).getByText(en.keys.valueWith(40, 'rpm'))).toBeTruthy();
    expect(within(panel).getByText(en.keys.valueWith(55, 'rpm'))).toBeTruthy();
    expect(within(panel).getByText('source log record 12')).toBeTruthy();
    expect(within(panel).getByText(w.releasedBy([], 2))).toBeTruthy();
    // The point says who writes it and its deadband.
    expect(screen.getByText(w.owner('kyubi'))).toBeTruthy();
    expect(screen.getByText(w.deadband(0.5, null))).toBeTruthy();
  });

  it('releases with one signed approval on the policy in force, naming the hold seen', async () => {
    const { node, fake } = engineFor({ 'look:writes': ok(holding), '/v1/writes/review': refuse(409, 'conflict') }, <Writes />);
    render(node);
    const panel = await screen.findByRole('region', { name: w.held });
    const release = within(panel).getByRole('button', { name: w.release });
    expect(release.getAttribute('data-primary')).toBe('true');
    await userEvent.click(release);
    await screen.findByText(en.refused.conflict);
    const asked = fake.calls.find((call) => call.path === '/v1/writes/review');
    expect(asked?.body).toEqual({ resource: 'write', candidate: { id: 'approvals', digest: 'cd'.repeat(32) }, change: { change: 'release', point: 'speed', hold: 'ab'.repeat(32) } });
  });

  it('offers no release to someone the policy does not let release it', async () => {
    const { node } = engineFor({ 'look:writes': ok({ ...holding, holds: [{ ...held, you_release: false }] }) }, <Writes />);
    render(node);
    const panel = await screen.findByRole('region', { name: w.held });
    expect(within(panel).queryByRole('button', { name: w.release })).toBeNull();
    expect(within(panel).getByText(w.releaseWho)).toBeTruthy();
  });
});

describe('a fenced point and its commissioning', () => {
  const approvals = { ...contract.writes.approvals, digest: 'cd'.repeat(32) };
  const fenced = (fence: unknown, you_commission: boolean) => ({ ...view, you_request: false, approvals, points: [{ ...point, owner: 'kyubi', deadband: null, fence, you_commission }] });

  it('says a point whose controller took the stale write is not proven, in the gateway\'s words', async () => {
    const words = 'the controller took a deliberately stale write (0/9), or did not say it refused: not proven';
    const { node } = engineFor({ 'look:writes': ok(fenced({ proven: false, words, by: 'bea', at_ms: 1 }, false)) }, <Writes />);
    render(node);
    expect(await screen.findByText(w.fenceNotProven(words))).toBeTruthy();
    expect(screen.queryByRole('button', { name: w.commission })).toBeNull();
  });

  it('commissions with one signed approval on the policy in force', async () => {
    const { node, fake } = engineFor({ 'look:writes': ok(fenced(null, true)), '/v1/writes/review': refuse(409, 'conflict') }, <Writes />);
    render(node);
    await userEvent.click(await screen.findByRole('button', { name: w.commission }));
    await screen.findByText(en.refused.conflict);
    const asked = fake.calls.find((call) => call.path === '/v1/writes/review');
    expect(asked?.body).toEqual({ resource: 'write', candidate: { id: 'approvals', digest: 'cd'.repeat(32) }, change: { change: 'commission', point: 'speed' } });
  });
});
