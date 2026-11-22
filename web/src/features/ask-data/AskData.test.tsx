import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import type { DataAnswerView, DataViewsView, SchemaDraftView } from '../../api/types';
import { App } from '../../app/App';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { fakeEngine, ok, settings, type Handler } from '../../test/fakeEngine';
import { askClaude, NOW } from '../../test/samples';

const t = en.data;
const SQL = 'SELECT source, received FROM sources ORDER BY received DESC';

const views: DataViewsView = {
  views: [{ name: 'sources', description: 'Each source and whether it is reading now.', columns: [{ name: 'source', type: 'text', description: 'Its name.' }] }],
  answer_rows: 1000, answer_bytes: 524_288, time_ms: 5000, view_rows: 5000,
};
const draft = (extra: Partial<SchemaDraftView> = {}): SchemaDraftView => ({
  sentence: 'Which source received the most?', state: 'ready', text: SQL, provider: 'claude', elapsed_ms: 1200, problem: null, ...extra,
});
const answer = (extra: Partial<DataAnswerView> = {}): DataAnswerView => ({
  sql: SQL, digest: 'ab'.repeat(32), state: 'ready', refused: null, columns: ['source', 'received'],
  rows: [['plc-1', 120], ['plc-2', null]], truncated: null, views: [{ view: 'sources', rows: 2, complete: true }], elapsed_ms: 30, ...extra,
});

async function onHome(routes: Record<string, Handler>) {
  window.location.hash = '#/';
  const fake = fakeEngine({ 'look:screens': ok(settings), 'look:ask_setup': ok(askClaude), '/v1/data/views': ok(views), ...routes });
  render(<App fetcher={fake.fetcher} now={() => NOW} />);
  fireEvent.change(await screen.findByLabelText(en.login.token), { target: { value: 'good-token' } });
  fireEvent.click(screen.getByRole('button', { name: en.login.submit }));
  await screen.findByRole('navigation', { name: en.nav.label });
  fireEvent.click(screen.getByRole('button', { name: en.ask }));
  return { fake, panel: screen.getByRole('complementary', { name: en.ask }) };
}

beforeEach(() => {
  window.sessionStorage.clear();
  window.localStorage.clear();
});

describe('Ask the data', () => {
  it('shows the drafted query as written, runs it only on a click, and shows the answer', async () => {
    const { fake, panel } = await onHome({
      '/v1/data/ask/start': ok({ id: 'data-draft-1' }),
      '/v1/data/ask/draft': ok(draft()),
      '/v1/data/run': ok({ id: 'data-query-1' }),
      '/v1/data/answer': ok(answer()),
    });
    fireEvent.change(await within(panel).findByLabelText(t.label), { target: { value: 'Which source received the most?' } });
    fireEvent.click(within(panel).getByRole('button', { name: t.ask }));
    expect((await within(panel).findByLabelText(t.queryLabel)).textContent).toBe(SQL);
    // Nothing has run yet: drafting is not running.
    expect(fake.calls.some((c) => c.path === '/v1/data/run')).toBe(false);
    fireEvent.click(within(panel).getByRole('button', { name: t.run }));
    expect(await within(panel).findByText('plc-1')).toBeTruthy();
    expect(within(panel).getByText(t.none)).toBeTruthy();
    expect(within(panel).getByText(t.answered(2, '0.0 s'))).toBeTruthy();
    expect(fake.calls.find((c) => c.path === '/v1/data/run')?.body).toEqual({ sql: SQL });
    expectAccessible(panel);
  });

  it('says why a query was not run and when an answer or a view was cut', async () => {
    const { panel } = await onHome({
      '/v1/data/ask/start': ok({ id: 'data-draft-1' }),
      '/v1/data/ask/draft': ok(draft()),
      '/v1/data/run': ok({ id: 'data-query-1' }),
      '/v1/data/answer': ok(answer({ state: 'refused', refused: 'only a SELECT is allowed', rows: [], columns: [], views: [] })),
    });
    fireEvent.change(await within(panel).findByLabelText(t.label), { target: { value: 'Delete everything' } });
    fireEvent.click(within(panel).getByRole('button', { name: t.ask }));
    fireEvent.click(await within(panel).findByRole('button', { name: t.run }));
    expect((await within(panel).findByRole('alert')).textContent).toContain('only a SELECT is allowed');
  });

  it('shows what stopped an answer early', async () => {
    const { panel } = await onHome({
      '/v1/data/ask/start': ok({ id: 'data-draft-1' }),
      '/v1/data/ask/draft': ok(draft()),
      '/v1/data/run': ok({ id: 'data-query-1' }),
      '/v1/data/answer': ok(answer({ truncated: 'rows', views: [{ view: 'sources', rows: 2, complete: false }] })),
    });
    fireEvent.change(await within(panel).findByLabelText(t.label), { target: { value: 'All sources' } });
    fireEvent.click(within(panel).getByRole('button', { name: t.ask }));
    fireEvent.click(await within(panel).findByRole('button', { name: t.run }));
    expect(await within(panel).findByText(t.truncated('rows'))).toBeTruthy();
    expect(within(panel).getByText(t.cut('sources'))).toBeTruthy();
  });

  it('says when no query was written', async () => {
    const { panel } = await onHome({
      '/v1/data/ask/start': ok({ id: 'data-draft-1' }),
      '/v1/data/ask/draft': ok(draft({ state: 'failed', text: null, problem: 'Ask is not set up here' })),
    });
    fireEvent.change(await within(panel).findByLabelText(t.label), { target: { value: 'Anything' } });
    fireEvent.click(within(panel).getByRole('button', { name: t.ask }));
    await waitFor(() => { expect(within(panel).getByRole('alert').textContent).toContain('Ask is not set up here'); });
    expect(within(panel).queryByRole('button', { name: t.run })).toBeNull();
  });
});
