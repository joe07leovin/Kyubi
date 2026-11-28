import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import contract from '../../api/contract.json';
import { engineFor, settings } from '../../test/fakeEngine';
import { en } from '../../strings/en';
import { LanguageTermBrowser } from './LanguageTermBrowser';

it('reads a page per cursor and starts again when a filter changes', async () => {
  const { node, fake } = engineFor({ 'look:language_terms': (query) => ({
    status: 200, body: query.after === null ? { ...contract.language_terms, next: 20 } : { ...contract.language_terms, items: [], next: null },
  }) }, <LanguageTermBrowser language="de" />, { settings: { ...settings, page_items: 1 } });
  const user = userEvent.setup();
  render(node);
  expect(await screen.findByText('Kreiselpumpe')).toBeTruthy();
  expect(screen.getByRole('button', { name: /Accept all/u })).toBeTruthy();
  fireEvent.click(screen.getByRole('button', { name: en.pager.next }));
  expect(await screen.findByText(en.languages.emptyTerms)).toBeTruthy();
  await user.selectOptions(screen.getByRole('combobox', { name: en.languages.typeFilter }), 'equipment_class');
  await user.type(screen.getByRole('searchbox'), 'zentrifugalpumpe');
  const reads = () => fake.calls.filter((call) => call.body.operation === 'language_terms').map((call) => call.body);
  await waitFor(() => { expect(reads()).toContainEqual(contract.language_terms_query); });
  expect(reads()).toContainEqual({ ...contract.language_terms_query, group: null, search: null, after: 20 });
  fireEvent.click(screen.getByRole('button', { name: en.languages.states.accepted }));
  await waitFor(() => { expect(reads()).toContainEqual({ ...contract.language_terms_query, state: 'accepted' }); });
  expect(fake.calls.some((call) => call.body.operation === 'language_term')).toBe(false);
});

it.each([
  ['Accept', 'language_accept'],
  ['Refuse', 'language_refuse'],
  ['Accept all 1 sure', 'language_accept_group'],
])('reviews %s against the displayed candidate and revision before apply', async (label, operation) => {
  const page = contract.language_terms;
  const { node, fake } = engineFor({
    'look:language_terms': () => ({ status: 200, body: page }),
    '/v1/context/review': () => ({ status: 200, body: { state: 'ready', value: { digest: 'd1', expires_at_ms: 1, approval_required: false } } }),
    '/v1/context/apply': () => ({ status: 200, body: { id: 'language-job' } }),
    '/v1/jobs/progress': () => ({ status: 200, body: { state: 'complete', result: null } }),
  }, <LanguageTermBrowser language="de" />);
  render(node);
  await userEvent.setup().click(await screen.findByRole('button', { name: label }));
  expect(await screen.findByText(en.languages.wordingSaved)).toBeTruthy();
  const item = page.items[0];
  if (!item) { throw new Error('Missing contract term'); }
  const row = { id: item.id, digest: item.candidate_digests[0] };
  expect(fake.calls.find((call) => call.path === '/v1/context/review')?.body).toEqual({
    resource: 'model', candidate: { id: 'languages', digest: page.revision },
    language: { operation, language: 'de', ...(operation === 'language_accept_group' ? { rows: [row] } : { row }) },
  });
});

it('retains typed link wording and both directions when review is refused', async () => {
  const term = contract.language_terms.items[0];
  if (!term) { throw new Error('Missing contract term'); }
  const { node, fake } = engineFor({
    'look:language_terms': () => ({ status: 200, body: { ...contract.language_terms, items: [
      { ...term, group: 'link_kind', candidates: [], candidate_digests: [], confidence: 'unknown' },
    ] } }),
    '/v1/context/review': () => ({ status: 409, body: { error: 'conflict' } }),
  }, <LanguageTermBrowser language="de" />);
  render(node);
  const user = userEvent.setup();
  await user.click(await screen.findByRole('button', { name: en.languages.editWording }));
  await user.type(screen.getByRole('textbox', { name: en.languages.columns.wording }), 'liefert');
  await user.type(screen.getByRole('textbox', { name: en.languages.reverseWording }), 'erhält');
  await user.click(screen.getByRole('button', { name: en.languages.saveWording }));
  await waitFor(() => { expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body.language).toEqual({
    operation: 'language_set_wording', id: term.id, language: 'de', label: 'liefert', back: 'erhält', synonyms: [],
  }); });
  expect(fake.calls.some((c) => c.path === '/v1/context/apply')).toBe(false);
  expect(screen.getByDisplayValue('erhält')).toBeTruthy();
});
