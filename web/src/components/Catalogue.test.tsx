import { fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { en } from '../strings/en';
import { Catalogue, SUGGESTED, type CatalogueItem } from './Catalogue';

const t = en.catalogue;
/** The page size the screens use in these tests (screens.toml `page_items` stand-in). */
const SIZE = 20;
const MANY = 500;
/** Ten times as many: what the page draws must not grow with the list. */
const MANY_MORE = MANY * 10;
const CATEGORIES = ['Standards', 'Company', 'Partners'];

function packs(n: number): CatalogueItem[] {
  return Array.from({ length: n }, (_, at) => ({
    id: `pack-${String(at)}`,
    title: `Pack ${String(at)}`,
    line: `What pack ${String(at)} is for`,
    category: CATEGORIES[at % CATEGORIES.length] ?? 'Standards',
    // Every tenth one says it is suggested, ranked by its own number.
    suggested: at % 10 === 0 ? at : null,
  }));
}

function show(items: readonly CatalogueItem[], onPick: (id: string) => void = () => undefined) {
  return render(<Catalogue id="t" label="Packs" items={items} size={SIZE} selected={null} onPick={onPick} detail={(item) => <p>{item.title} details</p>} />);
}

describe('Catalogue', () => {
  it('draws one window of rows however many packs there are, also while searching them', async () => {
    // The claim is proven by what is drawn, not by a clock: ten times the packs draw the same
    // number of rows and elements, so the work per render does not grow with the list.
    const drawn = (n: number) => {
      const view = show(packs(n));
      const list = screen.getByRole('listbox', { name: 'Packs' });
      const rows = within(list).getAllByRole('option').length;
      const elements = view.container.querySelectorAll('*').length;
      view.unmount();
      return { rows, elements };
    };
    const few = drawn(MANY);
    const more = drawn(MANY_MORE);
    expect(few.rows).toBe(SIZE);
    expect(more.rows).toBe(SIZE);
    // Only the counts in the category buttons and the like may differ, never a row per pack.
    expect(Math.abs(more.elements - few.elements)).toBeLessThan(SIZE);
    const user = userEvent.setup();
    show(packs(MANY));
    expect(screen.getByRole('button', { name: t.all(MANY) })).toBeTruthy();
    const list = screen.getByRole('listbox', { name: 'Packs' });
    await user.type(screen.getByRole('searchbox', { name: t.search }), 'pack 4');
    const found = within(list).getAllByRole('option');
    expect(found.length).toBeLessThanOrEqual(SIZE);
    await user.type(screen.getByRole('searchbox', { name: t.search }), '2');
    expect(within(list).getAllByRole('option').map((o) => o.id)).toContain('t-row-pack-42');
  });

  it('never shows more than three suggested cards, best ranked first', () => {
    show(packs(MANY));
    const suggested = within(screen.getByRole('region', { name: t.suggested })).getAllByRole('button');
    expect(suggested).toHaveLength(SUGGESTED);
    expect(suggested[0]?.textContent).toContain('Pack 0');
    expect(suggested[2]?.textContent).toContain('Pack 20');
  });

  it('filters by the packs own categories with their counts', () => {
    show(packs(30));
    fireEvent.click(screen.getByRole('button', { name: t.count('Company', 10) }));
    const list = screen.getByRole('listbox', { name: 'Packs' });
    expect(within(list).getAllByRole('option').every((o) => o.textContent.includes('Pack'))).toBe(true);
    expect(within(list).getAllByRole('option')).toHaveLength(10);
  });

  it('shows a suggestion once (above, not again in the list) until a search asks for all', async () => {
    show(packs(30));
    const list = screen.getByRole('listbox', { name: 'Packs' });
    expect(within(list).queryByRole('option', { name: /Pack 0 /u })).toBeNull();
    await userEvent.setup().type(screen.getByRole('searchbox', { name: t.search }), 'pack 0');
    expect(within(screen.getByRole('listbox', { name: 'Packs' })).getByRole('option', { name: /Pack 0 /u })).toBeTruthy();
  });

  it('has no details panel until one is picked: the list takes the full width', () => {
    show(packs(30));
    expect(screen.queryByRole('complementary', { name: t.details })).toBeNull();
  });

  it('walks with the arrow keys, moves its window, and picks with Enter; the pick shows on the right', () => {
    const picked: string[] = [];
    // None suggested: every pack is in the list.
    const { rerender } = show(packs(MANY).map((p) => ({ ...p, suggested: null })), (id) => { picked.push(id); });
    const list = screen.getByRole('listbox', { name: 'Packs' });
    expect(list.getAttribute('aria-activedescendant')).toBe('t-row-pack-0');
    for (let step = 0; step < SIZE + 2; step += 1) { fireEvent.keyDown(list, { key: 'ArrowDown' }); }
    expect(list.getAttribute('aria-activedescendant')).toBe(`t-row-pack-${String(SIZE + 2)}`);
    // The active row is inside the rendered window.
    expect(within(list).getByRole('option', { name: new RegExp(`Pack ${String(SIZE + 2)} `, 'u') })).toBeTruthy();
    fireEvent.keyDown(list, { key: 'ArrowUp' });
    fireEvent.keyDown(list, { key: 'Enter' });
    expect(picked).toEqual([`pack-${String(SIZE + 1)}`]);
    fireEvent.keyDown(list, { key: 'End' });
    expect(list.getAttribute('aria-activedescendant')).toBe(`t-row-pack-${String(MANY - 1)}`);
    rerender(<Catalogue id="t" label="Packs" items={packs(MANY)} size={SIZE} selected="pack-7" onPick={() => undefined} detail={(item) => <p>{item.title} details</p>} />);
    expect(within(screen.getByRole('complementary', { name: t.details })).getByText('Pack 7 details')).toBeTruthy();
  });
});
