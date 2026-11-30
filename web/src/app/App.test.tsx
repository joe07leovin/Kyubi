import contract from '../api/contract.json';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import { en } from '../strings/en';
import { expectAccessible } from '../test/a11y';
import { fakeEngine, ok, refuse, settings, type Handler } from '../test/fakeEngine';
import { NOW, askClaude, readings, ruleDetail, ruleList, sources, unsure, tag, liveReading } from '../test/samples';
import { App } from './App';
import { SETTLED_KEY } from '../api/firstRun';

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

function openNotifications() {
  fireEvent.click(screen.getByRole('button', { name: en.notifications.title }));
  return within(screen.getByRole('complementary', { name: en.notifications.title }));
}

beforeEach(() => {
  window.sessionStorage.clear();
  window.localStorage.clear();
  window.location.hash = '#/';
});

describe('App', () => {
  it('asks whether first-run set-up is running once per session, not on every page load', async () => {
    const fake = fakeEngine({ '/v1/first-run': refuse(410, 'finished') });
    const asked = () => fake.calls.filter((call) => call.path === '/v1/first-run').length;
    for (let load = 0; load < 3; load += 1) {
      const view = render(<App fetcher={fake.fetcher} now={() => NOW} />);
      expect(await screen.findByRole('heading', { name: en.password.title })).toBeTruthy();
      view.unmount();
    }
    expect(asked()).toBe(1);
  });

  it('asks again on the next page load while the box is still starting', async () => {
    let answers = 0;
    const fake = fakeEngine({ '/v1/first-run': () => { answers += 1; return answers === 1 ? { status: 503, body: {} } : { status: 410, body: { error: 'finished' } }; } });
    const asked = () => fake.calls.filter((call) => call.path === '/v1/first-run').length;
    const first = render(<App fetcher={fake.fetcher} now={() => NOW} />);
    expect(await screen.findByRole('heading', { name: en.firstRun.starting })).toBeTruthy();
    first.unmount();
    const second = render(<App fetcher={fake.fetcher} now={() => NOW} />);
    expect(await screen.findByRole('heading', { name: en.password.title })).toBeTruthy();
    second.unmount();
    expect(asked()).toBe(2);
  });

  it('forgets the kept answer when the box refuses the remembered session', async () => {
    window.sessionStorage.setItem(SETTLED_KEY, 'finished');
    window.sessionStorage.setItem('kyubi.front-door', 'stale-token');
    // The box was reset: it is in its wizard again, and the page shows it without a reload.
    const fake = fakeEngine({ 'look:screens': refuse(401, 'unauthorized'), '/v1/first-run': ok({ step: 'admin', code_required: true }) });
    render(<App fetcher={fake.fetcher} now={() => NOW} />);
    expect(await screen.findByRole('heading', { name: en.firstRun.admin.title })).toBeTruthy();
    expect(window.sessionStorage.getItem(SETTLED_KEY)).toBeNull();
  });

  it('a refused password sign-in asks the box again: a reset box shows its wizard without a reload', async () => {
    let reset = false;
    const fake = fakeEngine({
      '/v1/first-run': () => (reset ? { status: 200, body: { step: 'admin', code_required: true } } : { status: 410, body: { error: 'finished' } }),
      '/v1/login': () => { reset = true; return { status: 401, body: { error: 'wrong_password' } }; },
    });
    render(<App fetcher={fake.fetcher} now={() => NOW} />);
    await screen.findByRole('heading', { name: en.password.title });
    fireEvent.change(screen.getByLabelText(en.password.name), { target: { value: 'anna' } });
    fireEvent.change(screen.getByLabelText(en.password.password), { target: { value: 'nope' } });
    const form = screen.getByLabelText(en.password.password).closest('form');
    if (form === null) { throw new Error('the sign-in form'); }
    fireEvent.submit(form);
    expect(await screen.findByRole('heading', { name: en.firstRun.admin.title })).toBeTruthy();
  });

  it('a signed-in screen refused (401) asks the box once, not on every failed poll', async () => {
    let polls = 0;
    const { fake } = await logIn({ 'look:sources': () => { polls += 1; return polls > 1 ? { status: 401, body: { error: 'unauthorized' } } : { status: 200, body: sources }; } }, { ...settings, refresh_ms: 20 });
    const asked = () => fake.calls.filter((call) => call.path === '/v1/first-run').length;
    await waitFor(() => { expect(polls).toBeGreaterThan(5); });
    expect(asked()).toBe(2);
  });

  it('an outage on a signed-in screen asks nothing of first-run set-up (the paced retry is the polls)', async () => {
    let polls = 0;
    const { fake } = await logIn({ 'look:sources': () => { polls += 1; return polls > 1 ? 'unreachable' : { status: 200, body: sources }; } }, { ...settings, refresh_ms: 20 });
    const asked = () => fake.calls.filter((call) => call.path === '/v1/first-run').length;
    await waitFor(() => { expect(polls).toBeGreaterThan(5); });
    expect(asked()).toBe(1);
  });
  it('shows no "Site not named" crumb while the site has no name yet (set-up names it when signed)', async () => {
    const unnamed = { ...sources, overview: { ...sources.overview, site: null } };
    await logIn({ 'look:sources': ok(unnamed) });
    go('#/model');
    const crumb = await screen.findByRole('navigation', { name: en.shell.crumb });
    await waitFor(() => { expect(within(crumb).getByText(en.nav.model)).toBeTruthy(); });
    expect(within(crumb).queryByText(en.r2.unnamedSite)).toBeNull();
  });

  it('unmounts the closed Ask frame and preserves its draft when reopened', async () => {
    localStorage.setItem('kyubi.panel.width', '360');
    const { container } = await logIn({
      'look:sources': ok(sources),
      'look:ask_setup': ok(askClaude),
      '/v1/data/views': ok({ views: [], answer_rows: 1, answer_bytes: 1, time_ms: 1, view_rows: 1 }),
    });
    expect(container.querySelector('aside.ask-panel')).toBeNull();
    const toggle = screen.getByRole('button', { name: en.ask });
    fireEvent.click(toggle);
    expect(container.querySelector<HTMLElement>('.shell')?.style.getPropertyValue('--panel-preferred')).toBe('360px');
    const question = await screen.findByRole('combobox', { name: en.data.label });
    await userEvent.type(question, 'Show press temperatures');
    fireEvent.click(screen.getByRole('button', { name: en.r3.closeAsk }));
    await waitFor(() => { expect(container.querySelector('aside.ask-panel')).toBeNull(); });
    fireEvent.click(toggle);
    expect(await screen.findByRole('combobox', { name: en.data.label })).toHaveProperty('value', 'Show press temperatures');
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

  it('updates the current notice when its source recovers', async () => {
    let current = sources;
    await logIn({ 'look:sources': () => ({ status: 200, body: current }) }, { ...settings, refresh_ms: 20 });
    const notice = openNotifications();
    expect(await notice.findByText(/press-2/u)).toBeTruthy();
    current = { ...sources, sources: sources.sources.slice(0, 1) };
    expect(await notice.findByText(en.notifications.clear)).toBeTruthy();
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
    expect(await screen.findByText(en.r2.siteSummary(1, 1, 0))).toBeTruthy();
    expect(screen.getByRole('button', { name: en.notifications.title }).getAttribute('aria-describedby')).toBe('notifications-summary');
    expect(screen.getByText(en.notifications.summary(1, 0))).toBeTruthy();
    expect(openNotifications().getByText(/press-2/u)).toBeTruthy();
    // Home says how many tags wait and links to the one place they are named (Site › Tags).
    expect(await screen.findAllByText(en.home.tagsWaiting(1))).toHaveLength(1);
    expectAccessible(container);
  });

  it('declares every rail entry from the registry, each one opening its screen', async () => {
    await logIn({ 'look:sources': ok(sources), 'look:tag_pattern': ok({ ...contract.tag_pattern, waiting: 0 }), 'look:unsure': ok(unsure([])), 'look:rules': ok(ruleList), 'look:rule': ok(ruleDetail) });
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
    const notice = openNotifications();
    expect(await notice.findByText(en.unreachable.body)).toBeTruthy();
    await waitFor(() => {
      expect(screen.queryByText('Plant/Press 1/oil temperature')).toBeNull();
    });
    expect(fake.calls.length).toBeGreaterThan(0);
  });

  it('treats a Kyubi that stops answering mid-call like a stopped one: values dropped, notice visible', async () => {
    let hanging = false;
    await logIn(
      {
        'look:sources': () => (hanging ? 'hang' : { status: 200, body: sources }),
        'look:readings': () => (hanging ? 'hang' : { status: 200, body: readings }),
      },
      { refresh_ms: 20, page_items: 50, stale_after_ms: 120, change_wait_ms: 600_000, card_values: 12, calls_at_once: 4, notice_ms: 8_000, confirm_tags: 100 },
    );
    go('#/site?tab=in&selected=source%3Apress-1');
    expect(await screen.findByText('oil temperature')).toBeTruthy();
    hanging = true;
    const notice = openNotifications();
    expect(await notice.findByText(en.unreachable.body)).toBeTruthy();
    await waitFor(() => {
      expect(screen.queryByText('Plant/Press 1/oil temperature')).toBeNull();
    });
    hanging = false;
    await waitFor(() => {
      expect(notice.queryByText(en.unreachable.body)).toBeNull();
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
    const fake = fakeEngine({ 'look:screens': ok({ refresh_ms: 5, page_items: 50, stale_after_ms: 1_000, change_wait_ms: 600_000, card_values: 12, calls_at_once: 4, notice_ms: 8_000, confirm_tags: 100 }), 'look:unsure': ok(unsure([])) });
    render(
      <App
        now={() => NOW}
        fetcher={(path, init) => (typeof init.body === 'string' && init.body.includes('"sources"') ? slow() : fake.fetcher(path, init))}
      />,
    );
    fireEvent.change(await screen.findByLabelText(en.login.token), { target: { value: 'good-token' } });
    fireEvent.click(screen.getByRole('button', { name: en.login.submit }));
    await screen.findByText(en.r2.siteSummary(1, 1, 0));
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

  it('says the log disk is below its reserve on every screen until intake resumes', async () => {
    const healthy = { ...sources, sources: sources.sources.slice(0, 1) };
    let site: typeof sources = { ...healthy, overview: { ...healthy.overview, intake_paused_since_ms: NOW - 1000, set_aside_values: 41 } };
    await logIn({ 'look:sources': () => ({ status: 200, body: site }) }, { ...settings, refresh_ms: 20 });
    for (const hash of ['#/', '#/model', '#/site?tab=out']) {
      go(hash);
      const notice = openNotifications();
      const said = en.r2.diskLow(41, healthy.overview.reserve_bytes);
      expect(await notice.findByText((_, node) => node?.tagName === 'P' && node.textContent.includes(said))).toBeTruthy();
      fireEvent.click(screen.getByRole('button', { name: en.notifications.title }));
    }
    site = healthy;
    const notice = openNotifications();
    expect(await notice.findByText(en.notifications.clear)).toBeTruthy();
  });

  it('groups entirely stale readings with their cause in Notifications', async () => {
    const healthy = { ...sources, sources: sources.sources.slice(0, 1) };
    const old = { ...liveReading, at_ms: NOW - 180_000 };
    let values = { ...readings, page: { next: null, items: [old, { ...liveReading, point: 'another point' }] } };
    let site: typeof sources = healthy;
    await logIn({ 'look:sources': () => ({ status: 200, body: site }), 'look:readings': () => ({ status: 200, body: values }) }, { ...settings, refresh_ms: 20 });
    go('#/site?tab=in&selected=source%3Apress-1');
    await screen.findByText(en.sources.staleFor(3));
    const notice = openNotifications();
    expect(notice.queryByText(en.r3.lastKnown)).toBeNull();
    values = { ...readings, page: { next: null, items: [old] } };
    expect(await notice.findByText(en.r3.lastKnown)).toBeTruthy();
    site = sources;
    expect(await notice.findByText(/press-2/u)).toBeTruthy();
    expect(notice.queryByText(en.r3.lastKnown)).toBeNull();
  });
});

