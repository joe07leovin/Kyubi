import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { useQueryClient } from '@tanstack/react-query';
import { describe, expect, it } from 'vitest';
import { engineFor, ok, settings } from '../test/fakeEngine';
import { sources, readings } from '../test/samples';
import { usePoll, usePages } from './engine';
import { useUrlState } from './url';

function Probe({ name, question }: { readonly name: string; readonly question: 'sources' | 'readings' }) {
  const [view] = usePoll<import('../api/types').SourcesView | import('../api/types').ReadingsView>((client, signal) => question === 'sources' ? client.sources(signal) : client.readings({ after: null, limit: 1 }, signal), question);
  return <output aria-label={name}>{view.kind === 'ready' ? JSON.stringify(view.data) : view.kind}</output>;
}
function Reload() {
  const cache = useQueryClient();
  return <button onClick={() => { void cache.invalidateQueries({ queryKey: ['engine'] }); }}>Reload views</button>;
}
function UrlProbe() {
  const [tab, setTab] = useUrlState('tab'); const pages = usePages('tags');
  return <><output>{`${tab}:${pages.after ?? 'first'}`}</output><button onClick={() => { setTab('naming'); }}>Name</button><button onClick={() => { pages.next('opaque, /%cursor'); }}>Next</button></>;
}
describe('one engine cache and URL page state', () => {
  it('shares one request across observers and invalidates every observed view', async () => {
    let answer = sources;
    const { node, fake } = engineFor({ 'look:sources': () => ({ status: 200, body: answer }), 'look:readings': ok(readings) }, <><Probe name="left" question="sources" /><Probe name="right" question="sources" /><Probe name="values" question="readings" /><Reload /></>);
    render(node);
    await waitFor(() => { expect(screen.getByLabelText('left').textContent).toContain('press-1'); });
    expect(fake.calls.filter((call) => call.body.operation === 'sources')).toHaveLength(1);
    answer = { ...sources, overview: { ...sources.overview, named: 999 } };
    fireEvent.click(screen.getByRole('button'));
    await waitFor(() => { expect(screen.getByLabelText('right').textContent).toContain('999'); });
    expect(fake.calls.filter((call) => call.body.operation === 'readings')).toHaveLength(2);
    expect(fake.calls.filter((call) => call.body.operation === 'sources')).toHaveLength(2);
  });
  it('does not revive cached readings when another question recovers after an outage', async () => {
    let phase = 'up';
    const { node } = engineFor({
      'look:sources': () => phase === 'down' ? 'unreachable' : { status: 200, body: sources },
      'look:readings': () => phase === 'up' ? { status: 200, body: readings } : phase === 'down' ? 'unreachable' : 'hang',
    }, <><Probe name="site" question="sources" /><Probe name="values" question="readings" /></>, { settings: { ...settings, refresh_ms: 20 } });
    render(node);
    await waitFor(() => { expect(screen.getByLabelText('values').textContent).toContain('41'); });
    phase = 'down';
    await waitFor(() => { expect(screen.getByLabelText('values').textContent).toBe('unreachable'); });
    phase = 'partial';
    await waitFor(() => { expect(screen.getByLabelText('site').textContent).toContain('press-1'); });
    expect(screen.getByLabelText('values').textContent).toBe('unreachable');
    expect(screen.getByLabelText('values').textContent).not.toContain('41');
  });
  it('restores the tab and opaque paging cursor from the URL after remount', () => {
    const one = engineFor({}, <UrlProbe />); const view = render(one.node);
    fireEvent.click(screen.getByText('Name')); fireEvent.click(screen.getByText('Next'));
    const link = window.location.hash;
    view.unmount();
    act(() => { window.history.replaceState(null, '', link); });
    render(engineFor({}, <UrlProbe />).node);
    expect(screen.getByText('naming:opaque, /%cursor')).toBeTruthy();
  });
});
