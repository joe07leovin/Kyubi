// Each shipped visualiser, inside its own page, passes the screens' accessibility check with
// data in it: controls and tables named, ids unique, nothing tab-trapped.
import { act, render } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { expectAccessible } from '../../src/test/a11y';
import { CONTRACT } from '../../src/visualisers/contract';
import { Table } from '../table/main';
import { Trend } from '../trend/main';

const signals = [{ source: 'press-1', address: 'D:100', label: 'Oil temperature', unit: '°C' }];

function send(data: unknown) {
  act(() => { window.dispatchEvent(new MessageEvent('message', { data, source: window })); });
}

beforeEach(() => {
  vi.stubGlobal('ResizeObserver', class { observe() { return undefined; } disconnect() { return undefined; } });
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
});

describe('Shipped visualisers', () => {
  it('the table names itself and its sort buttons', () => {
    const { container } = render(<Table />);
    send({ kyubi: CONTRACT, type: 'init', theme: {}, settings: {} });
    send({ kyubi: CONTRACT, type: 'data', request: 0, take: 'latest_table', signals, from_ms: null, to_ms: null, now_ms: 2_000, data: { items: [{ source: 'press-1', address: 'D:100', point: 'D100', meaning: 'Oil temperature', value: '41.5', unit: '°C', quality: 'good', at_ms: 1_000, gap: null, unconfirmed: false, parts: [] }] } });
    expect(container.querySelector('caption')?.textContent).toBeTruthy();
    expectAccessible(container);
  });

  it('the trend names each chart by its signals and range', () => {
    const { container } = render(<Trend />);
    send({ kyubi: CONTRACT, type: 'init', theme: {}, settings: {} });
    send({ kyubi: CONTRACT, type: 'data', request: 0, take: 'time_series', signals, from_ms: 0, to_ms: 60_000, now_ms: 60_000, data: { series: [{ signal: { source: 'press-1', address: 'D:100' }, width_ms: 1_000, buckets: [[0, 40, 42, 41, 3]] }] } });
    const figure = container.querySelector('figure');
    expect(figure?.getAttribute('aria-label')).toContain('Oil temperature');
    expectAccessible(container);
  });
});
