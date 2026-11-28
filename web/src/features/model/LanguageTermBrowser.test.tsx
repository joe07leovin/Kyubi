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
  expect(screen.queryByRole('button', { name: /Accept all/u })).toBeNull();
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
