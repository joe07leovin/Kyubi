import contract from '../../api/contract.json';
import { engineFor, ok } from '../../test/fakeEngine';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import type { AdapterChoice, DraftConnection } from '../../api/types';
import { en } from '../../strings/en';
import { ConnectionReview, SignStep } from './SignStep';

it('shows exact before and after settings and point changes without exposing references', async () => {
  const next: DraftConnection = {
    id: 'press', adapter: 'device', version: '1', values: { address: 'new host', key: 'hidden reference' },
    points: ['new point'], found: [], test: null, replaces: true, certificates: {},
    secrets: { key: { by: 'Installer', at_ms: 1 } },
  };
  const adapter: AdapterChoice = {
    id: 'device', version: '1', direction: 'in', presentation: null,
    setup: { label: 'Device', description: '', fields: [
      { id: 'address', label: 'Endpoint', help: '', required: true, essential: null, max_bytes: 64, default: null, draft: null, kind: { type: 'text' } },
      { id: 'key', label: 'Key', help: '', required: true, essential: null, max_bytes: 64, default: null, draft: null, kind: { type: 'text' } },
    ] },
  };
  render(<ConnectionReview next={next} previous={{ values: { address: 'old host', key: 'old reference' }, points: ['old point'] }} adapter={adapter} />);
  await userEvent.click(screen.getByText(en.setup.reviewDetails));
  expect(screen.getByText('old host → new host')).toBeTruthy();
  expect(screen.getByText('new point')).toBeTruthy();
  expect(screen.getByText('old point')).toBeTruthy();
  expect(screen.getByText(en.setup.reviewSecretChanged)).toBeTruthy();
  expect(screen.queryByText(/hidden reference|old reference/u)).toBeNull();
});

it('explains why an existing connection cannot be compared when its active settings are missing', () => {
  const next: DraftConnection = {
    id: 'press', adapter: 'device', version: '1', values: { address: 'new host' },
    points: ['new point'], found: [], test: null, replaces: true, certificates: {}, secrets: {},
  };
  render(<ConnectionReview next={next} previous={undefined} adapter={undefined} />);
  expect(screen.getByText(en.setup.priorUnavailable)).toBeTruthy();
  expect(screen.queryByText(en.setup.reviewDetails)).toBeNull();
});

it('allows an acknowledged draft to be signed when the active settings cannot be read', async () => {
  const connection: DraftConnection = {
    id: 'press', adapter: 'device', version: '1', values: {}, points: ['D:100'],
    found: [], test: { at_ms: 1, ok: true, cause: null, field: null, preview: [] },
    replaces: true, certificates: {}, secrets: {},
  };
  const { node, fake } = engineFor({
    '/v1/set-up/review': ok(contract.review),
    '/v1/set-up/apply': ok({ id: 'sign-1' }),
    '/v1/jobs/progress': ok({ state: 'complete', result: null }),
  }, <SignStep view={{ view: 'draft-1', active: null, draft: {
    site_name: 'Packaging hall', schema: 'isa95', site_levels: {}, template: null, stack: [], sources: [connection],
    outputs: [{ ...connection, id: 'archive', replaces: false }], parts: {}, signed: null, changed: null,
  } }} reload={() => undefined} back={() => undefined} onChange={() => undefined} />);
  render(node);
  expect(screen.getByText(en.setup.reading).parentElement?.textContent).toMatch(/^Read a sample · Tested /u);
  expect(screen.getByText(en.setup.checked).parentElement?.textContent).toMatch(/^Settings checked · Tested /u);
  expect(screen.getByText(en.setup.signWithoutComparison, { exact: false })).toBeTruthy();
  const user = userEvent.setup();
  await user.click(screen.getByRole('checkbox', { name: en.setup.reviewAcknowledgement }));
  await user.click(screen.getByRole('button', { name: en.setup.sign }));
  expect(fake.calls.some((call) => call.path === '/v1/set-up/review')).toBe(true);
});
