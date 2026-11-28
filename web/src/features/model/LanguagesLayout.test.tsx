import { fireEvent, render, screen, within } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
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
  render(<LanguageTerms busy={false} onReviewGroup={onReviewGroup} rows={[
    { id: 101, term: 'Pump', kind: 'Kind', group: 'sure', wording: 'Bomba', evidence: 'Drawing' },
    { id: 207, term: 'Pressure', kind: 'Meaning', group: 'sure', wording: 'Pressao', evidence: 'Provider' },
    { id: 115, term: 'Drive', kind: 'Kind', group: 'unknown', wording: '', evidence: 'Disagreement' },
  ]} />);
  fireEvent.click(screen.getByRole('button', { name: 'Accept all 2 sure' }));
  expect(onReviewGroup).toHaveBeenCalledWith([101, 207]);
  expect(screen.queryByRole('button', { name: /accept all.*unknown/iu })).toBeNull();
});
