import { render, screen, within } from '@testing-library/react';
import { expect, it } from 'vitest';
import { en } from '../strings/en';
import { NotificationsPanel } from './NotificationsPanel';

it('describes the connection fault and the affected output once, with one action', () => {
  const fault = {
    id: 'source', name: 'Press', reason: 'connection refused', since: 0, reaches: '',
    affectedOutputs: ['Archive'], action: { label: 'Open source', href: '#/site?tab=in' },
  };
  render(<NotificationsPanel state={{ kind: 'faults', faults: [fault] }} now={0} waiting={0} onClose={() => undefined} />);
  const region = screen.getByRole('complementary', { name: en.notifications.title });
  expect(within(region).getByText(en.notifications.cannotConnect('Press', 'connection refused'))).toBeTruthy();
  expect(within(region).getByText('Archive gets nothing from it.')).toBeTruthy();
  expect(within(region).getAllByRole('link')).toHaveLength(1);
  expect(within(region).getByRole('button', { name: en.notifications.close }).className).toBe('icon-button');
});
