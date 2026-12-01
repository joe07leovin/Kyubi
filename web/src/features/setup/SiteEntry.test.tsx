import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import { en } from '../../strings/en';
import { engineFor, ok } from '../../test/fakeEngine';
import { NOW } from '../../test/samples';

import { SiteEntry } from './SiteEntry';

it('creates a central invitation only after the person submits the other site name', async () => {
  const { node, fake } = engineFor({ '/v1/link/admin': ok({ outcome: 'invitation', code: 'test-code', expires_at: 4 }) }, <SiteEntry join />);
  render(node);
  const user = userEvent.setup();
  expect(fake.calls.some((c) => c.path === '/v1/link/admin')).toBe(false);
  await user.type(screen.getByLabelText(en.setup.siteName), 'other-plant');
  await user.click(screen.getByRole('button', { name: en.setup.createCode }));
  expect(await screen.findByText('test-code')).toBeTruthy();
  expect(screen.getByText(en.setup.inviteExpires(en.at24(4, NOW)))).toBeTruthy();
  expect(fake.calls.filter((c) => c.path === '/v1/link/admin').map((c) => c.body)).toEqual([{ operation: 'invite', site: 'other-plant' }]);
});
