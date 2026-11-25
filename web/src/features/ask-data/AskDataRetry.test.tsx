import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, expect, it } from 'vitest';
import { engineFor, ok, refuse } from '../../test/fakeEngine';
import { en } from '../../strings/en';
import { AskData } from './AskData';

const views = ok({ views: [], answer_rows: 1, answer_bytes: 1, time_ms: 1, view_rows: 1 });

afterEach(() => { window.history.replaceState(null, '', '#/'); });

it('retries a failed initial draft read without sending a new question', async () => {
  window.history.replaceState(null, '', '#/?data-ask=draft-1');
  const path = '/v1/data/ask/draft';
  const { node, fake } = engineFor({ '/v1/data/views': views, [path]: refuse(503, 'unavailable') }, <AskData />);
  render(node);
  expect((await screen.findByRole('alert')).textContent).toBe(en.data.draftStopped);
  expect(screen.getByText(/Job draft-1/u)).toBeTruthy();
  await userEvent.click(screen.getByRole('button', { name: en.data.retryRead }));
  await waitFor(() => { expect(fake.calls.filter((call) => call.path === path)).toHaveLength(2); });
  expect(fake.calls.some((call) => call.path === '/v1/data/ask/start')).toBe(false);
});

it('replaces a cached running result with its read error and last update', async () => {
  window.history.replaceState(null, '', '#/?data-run=result-1');
  const running = ok({ sql: 'SELECT 1', digest: 'result', state: 'running', refused: null,
    elapsed_ms: 0, columns: [], rows: [], truncated: null, views: [] });
  const failure = refuse(503, 'unavailable');
  let first = true;
  const { node } = engineFor({ '/v1/data/views': views, '/v1/data/answer': () => {
    if (first) { first = false; return running(); }
    return failure();
  } }, <AskData />);
  render(node);
  expect((await screen.findByRole('alert')).textContent).toBe(en.data.resultStopped);
  expect(screen.getByText(/Job result-1.*Last update/u)).toBeTruthy();
});
