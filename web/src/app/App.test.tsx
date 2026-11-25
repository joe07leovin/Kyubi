import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { en } from '../strings/en';
import { expectAccessible } from '../test/a11y';
import { fakeEngine, ok, refuse, settings, type Handler } from '../test/fakeEngine';
import { NOW, readings, ruleDetail, ruleList, sources, unsure, tag, liveReading } from '../test/samples';
import { App } from './App';

function go(hash: string) {
  act(() => {
    window.location.hash = hash;
    window.dispatchEvent(new HashChangeEvent('hashchange'));
  });
}

async function logIn(routes: Record<string, Handler>, screenSettings = settings) {
  const fake = fakeEngine({ 'look:screens': ok(screenSettings), ...routes });
  const view = render(<App fetcher={fake.fetcher} now={() => NOW} />);
  fireEvent.change(await screen.findByLabelText(en.login.token), { target: { value: 'good-token' } });
  fireEvent.click(screen.getByRole('button', { name: en.login.submit }));
  await screen.findByRole('navigation', { name: en.nav.label });
  return { fake, ...view };
}

beforeEach(() => {
  window.sessionStorage.clear();
  window.localStorage.clear();
  window.location.hash = '#/';
});

describe('App', () => {
  it('shows no "Site not named" crumb while the site has no name yet (set-up names it when signed)', async () => {
    const unnamed = { ...sources, overview: { ...sources.overview, site: null } };
    await logIn({ 'look:sources': ok(unnamed) });
    go('#/model');
    const crumb = await screen.findByRole('navigation', { name: en.shell.crumb });
    await waitFor(() => { expect(within(crumb).getByText(en.nav.model)).toBeTruthy(); });
    expect(within(crumb).queryByText(en.r2.unnamedSite)).toBeNull();
  });

  it('starts with Ask closed and remembers opening, closing and theme without changing the URL', async () => {
    const { fake, unmount } = await logIn({ 'look:sources': ok(sources) });
    expect(screen.queryByRole('complementary', { name: en.ask })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: en.ask }));
    expect(screen.getByRole('complementary', { name: en.ask })).toBeTruthy();
    // The theme lives in Settings now; the top bar keeps only where you are, the box and Ask.
    go('#/settings');
    fireEvent.click(await screen.findByRole('button', { name: en.settings.dark }));
    expect(window.location.hash).not.toContain('ask=');
    unmount();
    render(<App fetcher={fake.fetcher} now={() => NOW} />);
    expect(await screen.findByRole('complementary', { name: en.ask })).toBeTruthy();
    expect(document.documentElement.dataset.theme).toBe('dark');
    fireEvent.click(screen.getByRole('button', { name: en.r3.closeAsk }));
    expect(screen.queryByRole('complementary', { name: en.ask })).toBeNull();
    expect(window.localStorage.getItem('kyubi.viewer.preferences.v1')).not.toContain('good-token');
  });

  it('remembers dismissal of this fault through reload but resurfaces a changed fault', async () => {
    let current = sources;
    const { fake, unmount } = await logIn({ 'look:sources': () => ({ status: 200, body: current }) }, { ...settings, refresh_ms: 20 });
    await screen.findByRole('alert', { name: en.r2.faultTitle });
    fireEvent.click(screen.getByRole('button', { name: en.r3.hideFault }));
    expect(screen.queryByRole('alert', { name: en.r2.faultTitle })).toBeNull();
    unmount();
    render(<App fetcher={fake.fetcher} now={() => NOW} />);
    await screen.findByText(en.r2.siteSummary(2, 1, 0));
    expect(screen.queryByRole('alert', { name: en.r2.faultTitle })).toBeNull();
    current = { ...sources, sources: sources.sources.map((source) => ({ ...source, down_since_ms: NOW })) };
    expect(await screen.findByRole('alert', { name: en.r2.faultTitle })).toBeTruthy();
  });

  it('asks for the login first and refuses a wrong token', async () => {
    const fake = fakeEngine({ 'look:screens': refuse(401, 'unauthorized') });
    const { container } = render(<App fetcher={fake.fetcher} />);
    expectAccessible(container);
    fireEvent.change(await screen.findByLabelText(en.login.token), { target: { value: 'forged' } });
    fireEvent.click(screen.getByRole('button', { name: en.login.submit }));
    expect(await screen.findByRole('alert')).toHaveProperty('textContent', en.login.refused);
    expect(screen.queryByRole('navigation')).toBeNull();
  });

  it('shows Home with the sources reading and what needs a person', async () => {
    const { container } = await logIn({ 'look:sources': ok(sources), 'look:unsure': ok(unsure([tag('TT1')])) });
    expect(await screen.findByText(en.r2.siteSummary(2, 1, 0))).toBeTruthy();
    const down = screen.getByRole('alert', { name: en.r2.faultTitle });
    expect(down.textContent).toContain('press-2');
    expect(down.textContent).toContain('stopped');
    expect(await screen.findAllByText(en.home.unsure(1))).toHaveLength(1);
    expectAccessible(container);
  });

  it('declares every rail entry from the registry, each one opening its screen', async () => {
    await logIn({ 'look:sources': ok(sources), 'look:unsure': ok(unsure([])), 'look:rules': ok(ruleList), 'look:rule': ok(ruleDetail) });
    const rail = screen.getByRole('navigation', { name: en.nav.label });
    for (const word of [en.nav.home, en.nav.site, en.nav.model, en.nav.rules, en.nav.decisions, en.nav.settings]) {
      expect(within(rail).getByRole('link', { name: word })).toBeTruthy();
    }
    expect(rail.querySelector('.rail-later')).toBeNull();
    go('#/decisions');
    expect(await screen.findByRole('heading', { level: 1, name: en.nav.decisions })).toBeTruthy();
    // One source: the rail's count is the screen's All (no names here, one rule version waiting).
    const all = await screen.findByRole('button', { name: `${en.decisions.all}1` });
    expect(all).toBeTruthy();
    await waitFor(() => { expect(within(rail).getByRole('link', { name: en.nav.decisions }).textContent).toContain('1'); });
    go('#/rules');
    expect(await screen.findByRole('heading', { level: 1, name: en.rules.title })).toBeTruthy();
    expect(await screen.findByRole('heading', { level: 2, name: 'Oil hot while the press is busy' })).toBeTruthy();
  });

  it('says Kyubi is not answering and stops showing values as live', async () => {
    let answering = true;
    const { fake } = await logIn({
      'look:sources': () => (answering ? { status: 200, body: sources } : 'unreachable'),
      'look:readings': () => (answering ? { status: 200, body: readings } : 'unreachable'),
    }, { ...settings, refresh_ms: 20 });
    go('#/site?tab=in&selected=source%3Apress-1');
    expect(await screen.findByText('oil temperature')).toBeTruthy();
    answering = false;
    expect(await screen.findByRole('alert', { name: en.unreachable.title })).toBeTruthy();
    await waitFor(() => {
      expect(screen.queryByText('Plant/Press 1/oil temperature')).toBeNull();
    });
    expect(fake.calls.length).toBeGreaterThan(0);
  });

  it('treats a Kyubi that stops answering mid-call like a stopped one: values dropped, banner up', async () => {
    let hanging = false;
    await logIn(
      {
        'look:sources': () => (hanging ? 'hang' : { status: 200, body: sources }),
        'look:readings': () => (hanging ? 'hang' : { status: 200, body: readings }),
      },
      { refresh_ms: 20, page_items: 50, stale_after_ms: 120, change_wait_ms: 600_000, card_values: 12 },
    );
    go('#/site?tab=in&selected=source%3Apress-1');
    expect(await screen.findByText('oil temperature')).toBeTruthy();
    hanging = true;
    expect(await screen.findByRole('alert', { name: en.unreachable.title })).toBeTruthy();
    await waitFor(() => {
      expect(screen.queryByText('Plant/Press 1/oil temperature')).toBeNull();
    });
    hanging = false;
    await waitFor(() => {
      expect(screen.queryByRole('alert', { name: en.unreachable.title })).toBeNull();
    });
    expect(await screen.findByText('oil temperature')).toBeTruthy();
  });

  it('never has two calls for the same view open at once, however slow Kyubi is', async () => {
    let open = 0;
    let most = 0;
    const slow = () => {
      open += 1;
      most = Math.max(most, open);
      return new Promise<Response>((resolve) => {
        window.setTimeout(() => {
          open -= 1;
          resolve(new Response(JSON.stringify(sources), { status: 200 }));
        }, 60);
      });
    };
    const fake = fakeEngine({ 'look:screens': ok({ refresh_ms: 5, page_items: 50, stale_after_ms: 1_000, change_wait_ms: 600_000, card_values: 12 }), 'look:unsure': ok(unsure([])) });
    render(
      <App
        now={() => NOW}
        fetcher={(path, init) => (typeof init.body === 'string' && init.body.includes('"sources"') ? slow() : fake.fetcher(path, init))}
      />,
    );
    fireEvent.change(await screen.findByLabelText(en.login.token), { target: { value: 'good-token' } });
    fireEvent.click(screen.getByRole('button', { name: en.login.submit }));
    await screen.findByText(en.r2.siteSummary(2, 1, 0));
    await new Promise((r) => window.setTimeout(r, 300));
    expect(most).toBe(1);
  });

  it('moves the focus to the screen title when a screen is chosen', async () => {
    await logIn({ 'look:sources': ok(sources), 'look:readings': ok(readings), 'look:unsure': ok(unsure([])) });
    go('#/site');
    await waitFor(() => {
      expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1, name: 'Plant' }));
    });
  });

  it('shows no banner for one old reading, one banner for an entirely old view, and never stacks faults', async () => {
    const healthy = { ...sources, sources: sources.sources.slice(0, 1) };
    const old = { ...liveReading, at_ms: NOW - 180_000 };
    let values = { ...readings, page: { next: null, items: [old, { ...liveReading, point: 'another point' }] } };
    let site: typeof sources = healthy;
    await logIn({ 'look:sources': () => ({ status: 200, body: site }), 'look:readings': () => ({ status: 200, body: values }) }, { ...settings, refresh_ms: 20 });
    go('#/site?tab=in&selected=source%3Apress-1');
    await screen.findByText(en.sources.staleFor(3));
    expect(document.querySelectorAll('.band')).toHaveLength(0);
    values = { ...readings, page: { next: null, items: [old] } };
    expect(await screen.findByRole('status', { name: en.r2.oldView })).toBeTruthy();
    expect(document.querySelectorAll('.band')).toHaveLength(1);
    site = sources;
    expect(await screen.findByRole('alert', { name: en.r2.faultTitle })).toBeTruthy();
    expect(document.querySelectorAll('.band')).toHaveLength(1);
    expect(screen.queryByRole('status', { name: en.r2.oldView })).toBeNull();
  });
});

