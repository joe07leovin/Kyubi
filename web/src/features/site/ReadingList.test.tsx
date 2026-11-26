import userEvent from '@testing-library/user-event';
import { fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { ReadingView } from '../../api/types';
import { en } from '../../strings/en';
import { engineFor, ok } from '../../test/fakeEngine';
import { AT } from '../../test/samples';
import { ReadingList, placed } from './ReadingList';

const s = en.sources;
const reading = (parts: readonly string[], i: number): ReadingView => ({
  source: 'plant-broker', address: `a${String(i)}`, point: parts.join('/'), meaning: null, value: '4.13', unit: 'bar',
  quality: 'good', at_ms: AT, gap: null, unconfirmed: true, parts,
});
const many = Array.from({ length: 500 }, (_, i) => reading(['Burnaby', 'PLC1', `GAA${String(1 + Math.floor(i / 50))}`, `TAC${String(i % 7)}`, `signal${String(i)}`], i));
const answer = (items: readonly ReadingView[]) => ok({ total: items.length, not_tracked: 0, replaying: null, page: { items, next: null } });

afterEach(() => { window.location.hash = ''; });

describe('latest readings', () => {
  it('places a name by its parts: the leading ones its group, then equipment and signal', () => {
    expect(placed(reading(['Burnaby', 'PLC1', 'GAA3', 'MAA1', 'waterPressurePV'], 0))).toMatchObject({ group: 'Burnaby › PLC1 › GAA3', equipment: 'MAA1', signal: 'waterPressurePV' });
    expect(placed(reading(['press-1', 'D:100'], 0))).toMatchObject({ group: '', equipment: 'press-1', signal: 'D:100' });
    expect(placed({ ...reading([], 0), point: 'lonely' })).toMatchObject({ group: '', equipment: '', signal: 'lonely' });
  });

  it('groups 500 signals by origin path and draws only the rows on screen', async () => {
    render(engineFor({ 'look:readings': answer(many), 'look:trend': ok({ series: [] }) }, <ReadingList source="plant-broker" />).node);
    expect(await screen.findByText(s.latest(500))).toBeTruthy();
    const group = screen.getByRole('button', { name: /Burnaby › PLC1 › GAA1/u });
    expect(group.getAttribute('aria-expanded')).toBe('true');
    expect(screen.getByText(s.groupLine(50, 0))).toBeTruthy();
    const drawn = screen.getAllByRole('row').length;
    expect(drawn).toBeLessThan(60);
    // Closing a group leaves its header.
    fireEvent.click(group);
    expect(group.getAttribute('aria-expanded')).toBe('false');
    expect(screen.queryByText('signal0')).toBeNull();
  });

  it('finds by words and lists flat, each name whole', async () => {
    render(engineFor({ 'look:readings': answer(many.slice(0, 20)), 'look:trend': ok({ series: [] }) }, <ReadingList source="plant-broker" />).node);
    await screen.findByText(s.latest(20));
    await userEvent.type(screen.getByRole('searchbox', { name: s.searchReadings }), 'signal7');
    expect(screen.getAllByText(/^signal7$/u)).toHaveLength(1);
    fireEvent.click(screen.getByRole('button', { name: s.flat }));
    expect(screen.queryByRole('button', { name: /Burnaby/u })).toBeNull();
    const table = screen.getByRole('table', { name: s.readings });
    expect(within(table).getByText('Burnaby/PLC1/GAA1/TAC0/signal7')).toBeTruthy();
  });
});
