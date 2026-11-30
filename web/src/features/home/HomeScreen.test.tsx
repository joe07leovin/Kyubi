import { fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { HomeScreen } from './HomeScreen';
import { engineFor, ok } from '../../test/fakeEngine';
import { profile, sources, upSource } from '../../test/samples';
import { en } from '../../strings/en';

describe('local site impact', () => {
  it('counts an output fault and shows its cause in site and selected-output impact', async () => {
    const site = { ...sources, sources: [upSource], overview: { ...sources.overview, outputs: [{ id: 'Archive', profile, state: 'stopped', cause: 'Archive refused connection', at_ms: sources.at_ms, backlog: 12, down_since_ms: sources.at_ms }] } };
    render(engineFor({ 'look:sources': ok(site) }, <HomeScreen />).node);
    expect(await screen.findByText(en.r2.siteSummary(1, 1, 0))).toBeTruthy();
    expect(screen.getByRole('region', { name: 'Plant' }).textContent).toContain('Archive refused connection');
    fireEvent.click(screen.getByRole('button', { name: /Archive.*Sends with/ }));
    expect(within(screen.getByRole('region', { name: 'Archive' })).getByText(/Archive refused connection/)).toBeTruthy();
    expect(window.location.hash).toContain('selected=output%3AArchive');
  });

  it('shows a held output as held, with why, in the fault colour, never as late nor as a raw state word', async () => {
    const why = 'Archive was signed on an older form: sign it again';
    const site = { ...sources, sources: [upSource], overview: { ...sources.overview, outputs: [{ id: 'Archive', profile, state: 'held', cause: why, at_ms: null, backlog: null, down_since_ms: null }] } };
    const { container } = render(engineFor({ 'look:sources': ok(site) }, <HomeScreen />).node);
    // Held is a fault (design system): counted as one, never as a warning.
    expect(await screen.findByText(en.r2.siteSummary(1, 1, 0))).toBeTruthy();
    const plant = screen.getByRole('region', { name: 'Plant' });
    expect(plant.textContent).toContain(en.r2.held);
    expect(plant.textContent).toContain(why);
    expect(plant.textContent).not.toContain(en.r2.late);
    expect(plant.querySelector('.state')?.className).toContain('state-fault');
    const node = container.querySelector('[data-flow-node="output:Archive"]');
    expect(node?.className).toContain('node-held');
    // One colour for held everywhere: the fault's, never the amber of stale or uncertain.
    expect(node?.getAttribute('data-tone')).toBe('fault');
    expect(container.querySelector('[data-flow-node="site:plant"]')?.getAttribute('data-tone')).toBe('fault');
    fireEvent.click(screen.getByRole('button', { name: /Archive.*Sends with/ }));
    const detail = screen.getByRole('region', { name: 'Archive' }).textContent;
    expect(detail).toContain(why);
    expect(detail.split(en.r2.held).join('')).not.toMatch(/\bheld\b/);
  });
});
