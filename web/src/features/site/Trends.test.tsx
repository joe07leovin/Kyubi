import { fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok } from '../../test/fakeEngine';
import { readings } from '../../test/samples';
import { CONTRACT } from '../../visualisers/contract';
import { Trends } from './Trends';

const t = en.source.trends;
const manifest = (id: string, title: string, take: string) => ({ id, version: '1.0.0', title, publisher: 'Kyubi', contract: CONTRACT, takes: [take], settings: [], network: false, entry: 'index.html', sha256: 'b'.repeat(64) });
const both = [manifest('trend', 'Trend', 'time_series'), manifest('table', 'Latest', 'latest_table')];

function installed(visualisers: unknown[]) {
  vi.stubGlobal('fetch', vi.fn((url: string) => url === '/visualisers/catalog.json'
    ? Promise.resolve(new Response(JSON.stringify({ contract: CONTRACT, visualisers }), { status: 200 }))
    : Promise.reject(new Error(`unexpected ${url}`))));
}

async function chooseSignal() {
  const picker = await screen.findByRole('combobox', { name: t.add });
  const first = within(picker).getAllByRole('option')[1]?.getAttribute('value');
  if (first === undefined || first === null) { throw new Error('A signal fixture is required'); }
  await userEvent.selectOptions(picker, first);
}

beforeEach(() => { localStorage.clear(); });
afterEach(() => { vi.unstubAllGlobals(); });

describe('Kept: trends drawn by installed visualisers', () => {
  it('puts each installed visualiser in a sandboxed slot by the data it takes', async () => {
    installed(both);
    const { node } = engineFor({ 'look:readings': ok(readings) }, <Trends />);
    const { container } = render(node);
    expect(await screen.findByText(t.empty)).toBeTruthy();
    expect(container.querySelector('iframe')).toBeNull();
    expect((await screen.findByRole('combobox', { name: t.add })).classList.contains('select')).toBe(true);
    await chooseSignal();
    const trend = await screen.findByTitle('Trend');
    const table = await screen.findByTitle('Latest');
    for (const frame of [trend, table]) {
      expect(frame.getAttribute('sandbox')).toBe('allow-scripts');
      expect(frame.getAttribute('referrerpolicy')).toBe('no-referrer');
    }
    expect(trend.getAttribute('src')).toBe('/visualisers/trend/index.html');
    expect(container.querySelector('.trend-main')?.contains(trend)).toBe(true);
    expect(container.querySelector('.trend-side')?.contains(table)).toBe(true);
    expectAccessible(container);
  });
  it('keeps working when a visualiser is removed, or none is installed', async () => {
    installed([both[0]]);
    const { node } = engineFor({ 'look:readings': ok(readings) }, <Trends />);
    render(node);
    await chooseSignal();
    expect(await screen.findByTitle('Trend')).toBeTruthy();
    expect(screen.queryByTitle('Latest')).toBeNull();
    expect(screen.getByRole('group', { name: t.range })).toBeTruthy();
  });
  it('says so when no visualiser is installed', async () => {
    installed([]);
    const { node } = engineFor({ 'look:readings': ok(readings) }, <Trends />);
    render(node);
    await chooseSignal();
    expect(await screen.findByText(t.none)).toBeTruthy();
  });
  it('adds and removes signals and changes the range at once, saved for the person', async () => {
    installed(both);
    const { node } = engineFor({ 'look:readings': ok(readings) }, <Trends />);
    const { unmount } = render(node);
    const add = await screen.findByRole('combobox');
    const choice = within(add).getAllByRole('option')[1];
    fireEvent.change(add, { target: { value: choice?.getAttribute('value') } });
    const chosen = screen.getByRole('list', { name: t.signals });
    expect(within(chosen).getAllByRole('listitem')).toHaveLength(1);
    fireEvent.click(screen.getByRole('button', { name: t.ranges(86_400_000) }));
    const saved: unknown = JSON.parse(localStorage.getItem('kyubi.viewer.views.v1') ?? 'null');
    expect(saved).toEqual({ signals: [{ source: 'press-1', address: 'D:100' }], range_ms: 86_400_000 });
    unmount();
    // Opened again, the view is the person's.
    const again = engineFor({ 'look:readings': ok(readings) }, <Trends />);
    render(again.node);
    const list = await screen.findByRole('list', { name: t.signals });
    expect(within(list).getAllByRole('listitem')).toHaveLength(1);
    fireEvent.click(await within(list).findByRole('button', { name: t.remove('Plant/Press 1/oil temperature') }));
    expect(within(screen.getByRole('list', { name: t.signals })).queryAllByRole('listitem')).toHaveLength(0);
  });
});
