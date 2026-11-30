import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { en } from '../strings/en';
import { EndList } from './SiteFlow';

it('shows a one-line named node with a short age, full hover timestamp and visible state', async () => {
  const at = Date.UTC(2025, 10, 14, 17, 6);
  const now = Date.UTC(2026, 10, 23);
  const select = vi.fn();
  const name = 'Plant-Line-Source-With-A-Long-Name';
  render(<EndList ends={[{ id: 'source:line', name, kind: 'Simulator', state: 'down', note: '', at, now }]}
    empty="" selected="source:line" onSelect={select} />);
  const node = screen.getByRole('button', { pressed: true });
  expect(within(node).getByTitle(name).classList.contains('truncate')).toBe(true);
  expect(within(node).getByText(en.site.stopped).textContent).toBe(en.site.stopped);
  expect(within(node).getByText(en.site.shortAge(now - at)).getAttribute('datetime')).toBe(new Date(at).toISOString());
  await userEvent.click(node);
  expect(select).toHaveBeenCalledWith('source:line');
});

it('draws a held box in the fault colour with its words, never the amber of stale (design system)', () => {
  render(<EndList ends={[{ id: 'output:db', name: 'db', kind: 'SQL', state: 'held', note: '' }, { id: 'output:late', name: 'late', kind: 'SQL', state: 'stale', note: '' }]}
    empty="" selected="output:db" onSelect={() => undefined} />);
  const held = screen.getByText(en.site.states.held);
  expect(held.className).toContain('state-fault');
  expect(screen.getByText(en.site.states.stale).className).toContain('state-warn');
});
