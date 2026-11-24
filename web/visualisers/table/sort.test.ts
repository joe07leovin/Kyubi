import { describe, expect, it } from 'vitest';
import type { ReadingView } from '../../src/api/types';

const row = (point: string, value: string | null, at: number): ReadingView => ({ source: 's', address: point, point, meaning: null, value, unit: null, quality: 'good', at_ms: at, gap: null, unconfirmed: false, parts: [] });

describe('the latest table', () => {
  it('sorts by signal, value (numbers, not text; gaps last) and age', async () => {
    document.body.innerHTML = '';
    const { sorted } = await import('./main');
    const rows = [row('b', '10', 3), row('a', '9', 1), row('c', null, 2)];
    expect(sorted(rows, 'signal', false).map((r) => r.point)).toEqual(['a', 'b', 'c']);
    expect(sorted(rows, 'value', false).map((r) => r.point)).toEqual(['a', 'b', 'c']);
    expect(sorted(rows, 'value', true).map((r) => r.point)).toEqual(['c', 'b', 'a']);
    expect(sorted(rows, 'age', false).map((r) => r.point)).toEqual(['b', 'c', 'a']);
  });
});
