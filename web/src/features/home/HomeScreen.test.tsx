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
});
