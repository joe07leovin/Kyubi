import { fireEvent, render, screen, within } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import contract from '../../api/contract.json';
import { engineFor, ok } from '../../test/fakeEngine';
import { LanguageTerms } from './LanguageTerms';
import { LanguagesLayout } from './LanguagesLayout';

it('distinguishes regional coverage and selects the exact language tag', () => {
  const onSelect = vi.fn();
  render(<LanguagesLayout packs={[
    { tag: 'pt-PT', use: 'Maintenance display', filled: 2, total: 7 },
    { tag: 'pt-BR', use: 'Workshop', filled: 0, total: 0 },
  ]} selectedTag="pt-PT" onSelect={onSelect} detail={<p>Maintenance display terms</p>} />);
  const portugal = screen.getByRole('button', { name: /pt-PT/u, pressed: true });
  expect(within(portugal).getByText('2 of 7')).toBeTruthy();
  const brazil = screen.getByRole('button', { name: /pt-BR/u, pressed: false });
  expect(within(brazil).queryByRole('meter')).toBeNull();
  fireEvent.click(brazil);
  expect(onSelect).toHaveBeenCalledWith('pt-BR');
  expect(screen.getByText('Maintenance display terms')).toBeTruthy();
});

it('offers bulk review only for eligible groups and passes their displayed IDs', () => {
  const onReviewGroup = vi.fn();
  render(<LanguageTerms language="de" busy={false} onReviewGroup={onReviewGroup} rows={[
    { id: 101, term: 'Pump', kind: 'Kind', group: 'sure', wording: 'Bomba', evidence: 'Drawing' },
    { id: 207, term: 'Pressure', kind: 'Meaning', group: 'sure', wording: 'Pressao', evidence: 'Provider' },
    { id: 115, term: 'Drive', kind: 'Kind', group: 'unknown', wording: '', evidence: 'Disagreement' },
  ]} />);
  fireEvent.click(screen.getByRole('button', { name: 'Accept all 2 sure' }));
  expect(onReviewGroup).toHaveBeenCalledWith([101, 207]);
  expect(screen.queryByRole('button', { name: /accept all.*unknown/iu })).toBeNull();
});

it('loads wording and provenance only for the expanded term', async () => {
  const { node, fake } = engineFor({ 'look:language_term': ok(contract.language_term) },
    <LanguageTerms language="de" busy={false} onReviewGroup={vi.fn()} rows={[
      { id: 20, term: 'Centrifugal pump', kind: 'Kind', group: 'sure', wording: '', evidence: '' },
    ]} />);
  render(node);
  expect(fake.calls.filter((call) => call.body.operation === 'language_term')).toHaveLength(0);
  const term = screen.getByRole('button', { name: 'Centrifugal pump' });
  fireEvent.click(term);
  expect(await screen.findByText('Kreiselpumpe')).toBeTruthy();
  expect(screen.getByText('Zentrifugalpumpe')).toBeTruthy();
  expect(screen.getByText(/Wikidata.*Q627111.*2545005845.*CC0/u)).toBeTruthy();
  expect(fake.calls.filter((call) => call.body.operation === 'language_term').map((call) => call.body)).toEqual([contract.language_term_query]);
  fireEvent.click(term);
  expect(screen.queryByText('Kreiselpumpe')).toBeNull();
});

it('keeps a missing regional wording empty', async () => {
  const { node } = engineFor({ 'look:language_term': ok({ language: 'de-DE', id: 20, wording: null }) },
    <LanguageTerms language="de-DE" busy={false} onReviewGroup={vi.fn()} rows={[
      { id: 20, term: 'Centrifugal pump', kind: 'Kind', group: 'unknown', wording: '', evidence: '' },
    ]} />);
  render(node);
  fireEvent.click(screen.getByRole('button', { name: 'Centrifugal pump' }));
  expect(await screen.findByText('No wording in de-DE for this term.')).toBeTruthy();
});
