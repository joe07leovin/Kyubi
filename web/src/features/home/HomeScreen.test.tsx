import { fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { HomeScreen } from './HomeScreen';
import { engineFor, ok } from '../../test/fakeEngine';
import { profile, sources, upSource } from '../../test/samples';
import { en } from '../../strings/en';

describe('local site impact', () => {
  it('counts an output fault and shows its cause in site and selected-output impact', async () => {
    const site = { ...sources, sources: [upSource], overview: { ...sources.overview, outputs: [{ id: 'Archive', profile, state: 'stopped', cause: 'Archive refused connection', at_ms: sources.at_ms, backlog: 12 }] } };
    render(engineFor({ 'look:sources': ok(site) }, <HomeScreen />).node);
    expect(await screen.findByText(en.r2.siteSummary(1, 1, 0))).toBeTruthy();
    expect(screen.getByRole('region', { name: 'Plant' }).textContent).toContain('Archive refused connection');
    fireEvent.click(screen.getByRole('button', { name: /Archive.*Sends with/ }));
    expect(within(screen.getByRole('region', { name: 'Archive' })).getByText(/Archive refused connection/)).toBeTruthy();
    expect(window.location.hash).toContain('selected=output%3AArchive');
  });

  it('shows a held output as held, with why, never as late nor as a raw state word', async () => {
    const why = 'Archive was signed on an older form: sign it again';
    const site = { ...sources, sources: [upSource], overview: { ...sources.overview, outputs: [{ id: 'Archive', profile, state: 'held', cause: why, at_ms: null, backlog: null }] } };
    const { container } = render(engineFor({ 'look:sources': ok(site) }, <HomeScreen />).node);
    expect(await screen.findByText(en.r2.siteSummary(1, 0, 1))).toBeTruthy();
    const plant = screen.getByRole('region', { name: 'Plant' }).textContent ?? '';
    expect(plant).toContain(en.r2.held);
    expect(plant).toContain(why);
    expect(plant).not.toContain(en.r2.late);
    expect(container.querySelector('[data-flow-node="output:Archive"]')?.className).toContain('node-held');
    fireEvent.click(screen.getByRole('button', { name: /Archive.*Sends with/ }));
    const detail = screen.getByRole('region', { name: 'Archive' }).textContent ?? '';
    expect(detail).toContain(why);
    expect(detail.split(en.r2.held).join('')).not.toMatch(/\bheld\b/);
  });
});
