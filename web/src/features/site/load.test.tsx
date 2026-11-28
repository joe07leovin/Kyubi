// 2,000 tags Kyubi is not sure of: the page holds one page of them (the engine's page size),
// walks all of them by cursor, and each page turn costs the same work: one request of one page,
// one page of rows on screen. Proven by what is asked and drawn, not by a clock.
import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { engineFor } from '../../test/fakeEngine';
import contract from '../../api/contract.json';
import { Tags } from '../../app/TagReview';

const TAGS = 2_000;
const PAGE = 100; // config/screens.toml page_items
/** Only a guard against a hang; the claim is the work counted, not the time. */
const HANG_GUARD_MS = 120_000;

describe('2,000 unsure tags', () => {
  afterEach(() => { window.location.hash = ''; });

  it('are paged, the screen holds one page, and every page turn costs one request and one page of rows', async () => {
    window.location.hash = '#/site?tab=tags';
    const { node, fake } = engineFor(
      { 'look:tag_pattern': (body) => {
        const after = Number(body.after ?? 0);
        const length = Math.min(Number(body.limit), TAGS - after);
        const items = Array.from({ length }, (_, offset) => {
          const name = 'TT' + String(after + offset).padStart(4, '0');
          return { ...contract.tag_pattern.rows.items[0], name, tag: { device: 'PLC', address: name } };
        });
        return { status: 200, body: { ...contract.tag_pattern, total: TAGS, waiting: TAGS, fit: TAGS, listed: TAGS,
          missing: [], group_counts: { fit: TAGS }, rows: { items, next: after + length < TAGS ? String(after + length) : null } } };
      } },
      <Tags />,
      { settings: { refresh_ms: 60_000, page_items: PAGE, stale_after_ms: 15_000, change_wait_ms: 600_000, card_values: 12, calls_at_once: 4, notice_ms: 8_000, confirm_tags: 100 } },
    );
    const asked = () => fake.calls.filter((c) => c.body.operation === 'tag_pattern').length;
    const view = render(node);
    await screen.findByText('TT0000');
    expect(asked()).toBe(1);
    const elements: number[] = [];
    for (let page = 1; page < TAGS / PAGE; page += 1) {
      const next = screen.getByRole('button', { name: en.pager.next });
      fireEvent.click(next);
      await screen.findByText(`TT${String(page * PAGE).padStart(4, '0')}`);
      // One turn, one request: never the pages before it again.
      expect(asked()).toBe(page + 1);
      // A fresh page previews three tags. Expand it to verify that all 100 rows are available.
      const previewRows = screen.getAllByRole('row');
      expect(previewRows).toHaveLength(6);
      expect(previewRows.at(-1)?.textContent).toBe(en.tags.showMoreRows(PAGE - 3));
      fireEvent.click(screen.getByRole('button', { name: en.tags.showMoreRows(PAGE - 3) }));
      expect(screen.getAllByRole('row')).toHaveLength(PAGE + 3);
      elements.push(view.container.querySelectorAll('*').length);
    }
    // What is drawn does not grow with the pages walked: the last page holds what the second did.
    expect(new Set(elements).size).toBe(1);
    expect(screen.getByText('TT1999')).toBeTruthy();
    expect(screen.getByRole('button', { name: en.pager.next }).hasAttribute('disabled')).toBe(true);
    const asks = fake.calls.filter((c) => c.body.operation === 'tag_pattern');
    expect(asks.every((c) => c.body.limit === PAGE)).toBe(true);
    expect(asks.map((c) => Number(c.body.after ?? 0))).toEqual(Array.from({ length: TAGS / PAGE }, (_, page) => page * PAGE));
  }, HANG_GUARD_MS);
});
