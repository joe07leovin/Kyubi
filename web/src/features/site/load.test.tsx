// 2,000 tags Kyubi is not sure of: the page holds one page of them (the engine's page size),
// walks all of them by cursor, and each page turn is measured, not assumed.
import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { engineFor } from '../../test/fakeEngine';
import contract from '../../api/contract.json';
import { Tags } from './Tags';

const TAGS = 2_000;
const PAGE = 100; // config/screens.toml page_items
const BUDGET_MS = 1_000; // the slice's "under one second"

describe('2,000 unsure tags', () => {
  afterEach(() => { window.location.hash = ''; });

  it('are paged, the screen holds one page, and every page turn is under one second', async () => {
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
      { settings: { refresh_ms: 60_000, page_items: PAGE, stale_after_ms: 15_000, change_wait_ms: 600_000, card_values: 12, calls_at_once: 4, notice_ms: 8_000 } },
    );
    const first = performance.now();
    render(node);
    await screen.findByText('TT0000');
    const turns = [performance.now() - first];
    for (let page = 1; page < TAGS / PAGE; page += 1) {
      const next = screen.getByRole('button', { name: en.pager.next });
      const started = performance.now();
      fireEvent.click(next);
      await screen.findByText(`TT${String(page * PAGE).padStart(4, '0')}`);
      turns.push(performance.now() - started);
      // A fresh page previews three tags. Expand it to verify that all 100 rows are available.
      const previewRows = screen.getAllByRole('row');
      expect(previewRows).toHaveLength(6);
      expect(previewRows.at(-1)?.textContent).toBe(en.tags.showMoreRows(PAGE - 3));
      fireEvent.click(screen.getByRole('button', { name: en.tags.showMoreRows(PAGE - 3) }));
      expect(screen.getAllByRole('row')).toHaveLength(PAGE + 3);
    }
    expect(screen.getByText('TT1999')).toBeTruthy();
    expect(screen.getByRole('button', { name: en.pager.next }).hasAttribute('disabled')).toBe(true);
    const asks = fake.calls.filter((c) => c.body.operation === 'tag_pattern');
    expect(asks.every((c) => c.body.limit === PAGE)).toBe(true);
    expect(asks.map((c) => Number(c.body.after ?? 0))).toEqual(Array.from({ length: TAGS / PAGE }, (_, page) => page * PAGE));
    const slowest = Math.max(...turns);
    const mean = turns.reduce((a, b) => a + b, 0) / turns.length;
    console.info(`2,000 unsure tags: ${String(turns.length)} pages; first ${turns[0]?.toFixed(0) ?? ''} ms, mean ${mean.toFixed(0)} ms, slowest ${slowest.toFixed(0)} ms`);
    expect(slowest).toBeLessThan(BUDGET_MS);
    // The test may take as long as its pages are allowed to: every turn within the budget.
  }, (TAGS / PAGE + 1) * BUDGET_MS);
});
