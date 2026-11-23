import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import type { AdapterChoice, DraftConnection } from '../../api/types';
import { en } from '../../strings/en';
import { ConnectionReview } from './SignStep';

it('shows exact before and after settings and point changes without exposing references', async () => {
  const next: DraftConnection = {
    id: 'press', adapter: 'device', version: '1', values: { address: 'new host', key: 'hidden reference' },
    points: ['new point'], found: [], test: null, replaces: true, certificates: {},
    secrets: { key: { by: 'Installer', at_ms: 1 } },
  };
  const adapter: AdapterChoice = {
    id: 'device', version: '1', direction: 'in', presentation: null,
    setup: { label: 'Device', description: '', fields: [
      { id: 'address', label: 'Endpoint', help: '', required: true, max_bytes: 64, default: null, draft: null, kind: { type: 'text' } },
      { id: 'key', label: 'Key', help: '', required: true, max_bytes: 64, default: null, draft: null, kind: { type: 'text' } },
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
