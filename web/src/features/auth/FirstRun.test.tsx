import { fireEvent, render, screen, within, waitFor } from '@testing-library/react';
import { StrictMode } from 'react';
import { beforeEach, describe, expect, it } from 'vitest';
import { App } from '../../app/App';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import type { SetupDraftView } from '../../api/types';
import { fakeEngine, ok, refuse, settings, type Handler } from '../../test/fakeEngine';
import { askOff, NOW, sources } from '../../test/samples';

const t = en.firstRun;
const KEY = 'K7QF-2M9X-VR4D-8HTL-PW3C';
const TOKEN = 'session-token';
const point = (address: string) => ({ channel: { address, encoding: 'u16' }, name: null, group: null, path: [], details: {} });
const draft = (sources: SetupDraftView['draft']['sources']): SetupDraftView => ({ view: 'draft-1', draft: { site_name: null, schema: null, template: null, stack: [], sources, outputs: [], parts: {}, signed: null, changed: null } });
const nothing = draft([]);
const press = draft([{ id: 'press-1', adapter: 'reader', version: '1.0.0', values: {}, secrets: {}, points: [], found: [point('D:100'), point('D:101')], test: null, replaces: false }]);
const ready = {
  '/v1/first-run': ok({ step: 'recovery', code_required: false }),
  '/v1/login': ok({ token: TOKEN, name: 'Anna' }),
  '/v1/first-run/recovery': ok({ key: KEY }),
  '/v1/first-run/finish': ok({ step: 'done' }),
};

/** Signs in, stores the key and arrives at step 3. */
async function toStepThree() {
  await screen.findByRole('heading', { name: t.signIn.title });
  type(en.password.name, 'Anna');
  type(en.password.password, 'correct horse battery');
  fireEvent.click(screen.getByRole('button', { name: en.password.submit }));
  fireEvent.click(await screen.findByRole('button', { name: t.recovery.make }));
  await screen.findByText(KEY);
  fireEvent.click(screen.getByLabelText(t.recovery.stored));
  fireEvent.click(screen.getByRole('button', { name: t.next }));
  // The connectors step always shows; none came with this box, so going on installs none.
  await screen.findByText(en.plugins.noneBundled);
  fireEvent.click(screen.getByRole('button', { name: t.connect.goNone }));
  await screen.findByRole('heading', { name: t.site.title });
}

function box(routes: Record<string, Handler>) {
  const fake = fakeEngine({ 'look:screens': ok(settings), 'look:sources': ok(sources), ...routes });
  const view = render(<App fetcher={fake.fetcher} now={() => NOW} />);
  return { fake, ...view };
}

function type(label: string, value: string) {
  fireEvent.change(screen.getByLabelText(label), { target: { value } });
}

beforeEach(() => {
  window.sessionStorage.clear();
  window.localStorage.clear();
  window.location.hash = '#/';
});

describe('First run', () => {
  it('makes the admin, shows the recovery key once, needs "stored", then hands over to the set-up form', async () => {
    let tries = 0;
    const { fake, container } = box({
      '/v1/first-run': ok({ step: 'admin', code_required: true }),
      '/v1/first-run/admin': (body) => {
        tries += 1;
        return body.code === '4821-7736' ? { status: 200, body: { token: TOKEN, name: 'Anna' } } : { status: 401, body: { error: 'wrong_code', message: '' } };
      },
      '/v1/first-run/recovery': ok({ key: KEY }),
      '/v1/first-run/finish': ok({ step: 'done' }),
      'look:setup_draft': ok(nothing),
      'look:setup_choices': ok({ schemas: [], adapters: [], collector: null, templates: [{ id: 'water-wastewater', label: 'Water and wastewater', description: 'ISA-95', card: null, schema: 'isa95', machine_kinds: [], sources: [], outputs: [], rules: [], stack: [], samples: [] }] }),
    });
    expect(await screen.findByRole('heading', { name: t.admin.title })).toBeTruthy();
    expect(screen.getByText(t.of(1))).toBeTruthy();
    // Kyubi's mark and name head every step.
    expect(screen.getByText(en.shell.brand)).toBeTruthy();
    expectAccessible(container);
    const next = () => screen.getByRole('button', { name: t.next });
    // A closed way on says why, beside the button.
    expect(next()).toHaveProperty('disabled', true);
    expect(next().getAttribute('aria-describedby')).toBe('admin-why');
    expect(screen.getByText(t.why.needs([t.why.code, t.why.name, t.why.password]))).toBeTruthy();
    type(t.admin.code, '1111-2222');
    type(t.admin.name, 'Anna');
    type(t.admin.password, 'too short');
    // Too short: said under the field, and the way on stays closed.
    expect(screen.getByText(t.admin.passwordHelp).getAttribute('role')).toBe('alert');
    expect(next()).toHaveProperty('disabled', true);
    expect(screen.getByText(t.why.needs([t.why.password]))).toBeTruthy();
    type(t.admin.password, 'correct horse battery');
    // Open: no reason left, the primary action.
    expect(next()).toHaveProperty('disabled', false);
    expect(next().getAttribute('aria-describedby')).toBeNull();
    expect(next().hasAttribute('data-primary')).toBe(true);
    fireEvent.click(next());
    expect(await screen.findByText(t.refused('wrong_code'))).toBeTruthy();
    type(t.admin.code, '4821-7736');
    fireEvent.click(next());
    expect(await screen.findByRole('heading', { name: t.recovery.title })).toBeTruthy();
    fireEvent.click(await screen.findByRole('button', { name: t.recovery.make }));
    expect(await screen.findByText(KEY)).toBeTruthy();
    expect(tries).toBe(2);
    expectAccessible(container);
    // Not stored yet: no way on, and it says so.
    expect(next()).toHaveProperty('disabled', true);
    expect(screen.getByText(t.why.needs([t.why.stored]))).toBeTruthy();
    expect(screen.getByText(en.shell.brand)).toBeTruthy();
    fireEvent.click(screen.getByLabelText(t.recovery.stored));
    fireEvent.click(next());
    // The connectors step always shows, even with none to offer.
    expect(await screen.findByRole('heading', { name: t.connect.title })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: t.connect.goNone }));
    expect(await screen.findByRole('heading', { name: t.site.title })).toBeTruthy();
    expect(screen.getByText(en.shell.brand)).toBeTruthy();
    // The three starts: found (nothing yet, and why), Ask, and the template named as later.
    expect(await screen.findByText(t.site.nothingFound)).toBeTruthy();
    expect(screen.getByRole('radio', { name: new RegExp(t.site.found) })).toHaveProperty('checked', true);
    expect(screen.getByRole('radio', { name: new RegExp(t.site.ask) })).toBeTruthy();
    // The site templates this Kyubi offers are a start of their own, named.
    expect(await screen.findByRole('radio', { name: new RegExp(t.site.template) })).toBeTruthy();
    expect(screen.getByText('Water and wastewater')).toBeTruthy();
    expect(screen.getByRole('button', { name: t.site.later })).toBeTruthy();
    expectAccessible(container);
    const finish = fake.calls.find((c) => c.path === '/v1/first-run/finish');
    expect(finish?.body).toEqual({ stored: true });
    expect(finish?.token).toBe(`Bearer ${TOKEN}`);
    fireEvent.click(screen.getByRole('button', { name: t.site.go }));
    await screen.findByRole('navigation', { name: en.nav.label });
    expect(window.location.hash).toBe('#/setup');
    // The session is the admin's, carried to the engine.
    await waitFor(() => { expect(fake.calls.some((c) => c.path === '/v1/look' && c.token === `Bearer ${TOKEN}`)).toBe(true); });
  });

  it('choose what to connect: the cards that came with Kyubi, searchable and by kind; only the ticked ones are installed', async () => {
    const card = (id: string, group: string, tags: string[], ticked: boolean, installed = false) => ({ id, version: '1.0.0', group, description: `${id} line`, icon: ['M2 2h4'], tags, ticked, installed });
    const offer = [card('native-opcua', 'plant', ['Plant', 'Poll', 'OPC UA'], true), card('native-sap', 'business', ['Business', 'SAP'], false), card('native-mqtt-json', 'out', ['Output', 'MQTT'], true, true)];
    const { fake, container } = box({
      ...ready,
      '/v1/first-run/plugins': (body) => (Array.isArray(body.install)
        ? { status: 202, body: { job: '1', done: false, results: body.install.map((id: unknown) => ({ id, result: 'waiting' })) } }
        : { status: 200, body: { plugins: offer } }),
      // Asked about until it is done (the install runs as a job).
      '/v1/first-run/plugins/job': () => ({ status: 200, body: { job: '1', done: true, results: [{ id: 'native-sap', result: 'installed' }] } }),
      'look:setup_draft': ok(nothing),
    });
    await screen.findByRole('heading', { name: t.signIn.title });
    type(en.password.name, 'Anna');
    type(en.password.password, 'correct horse battery');
    fireEvent.click(screen.getByRole('button', { name: en.password.submit }));
    fireEvent.click(await screen.findByRole('button', { name: t.recovery.make }));
  await screen.findByText(KEY);
    fireEvent.click(screen.getByLabelText(t.recovery.stored));
    fireEvent.click(screen.getByRole('button', { name: t.next }));
    expect(await screen.findByRole('heading', { name: t.connect.title })).toBeTruthy();
    expect(screen.getByText(t.of(3))).toBeTruthy();
    // Not finished yet: a package can still be installed.
    expect(fake.calls.some((c) => c.path === '/v1/first-run/finish')).toBe(false);
    // One catalogue: the suggested ones (this box's role) on top, the compact list below.
    const list = () => screen.getByRole('listbox', { name: en.plugins.list });
    const rows = () => within(list()).queryAllByRole('option');
    const ticked = (name: string) => within(list()).getByRole('option', { name: new RegExp(name) }).getAttribute('aria-selected');
    // The suggested one is shown once, on top, ticked; the list holds the rest.
    expect(rows()).toHaveLength(2);
    const suggested = () => within(screen.getByRole('region', { name: en.catalogue.suggested })).getByRole('button', { name: /native-opcua/u });
    expect(within(screen.getByRole('region', { name: en.catalogue.suggested })).getAllByRole('button')).toHaveLength(1);
    // Ticked for this box's role (and the one already installed): tinted and ticked, only then.
    expect(suggested().getAttribute('aria-pressed')).toBe('true');
    expect(suggested().querySelector('.tick[data-on="true"]')).not.toBeNull();
    expect(ticked('native-sap')).toBe('false');
    expect(screen.getByText(en.plugins.ticked(2))).toBeTruthy();
    expectAccessible(container);
    // By the package's own category, and by a word of its card.
    fireEvent.click(screen.getByRole('button', { name: en.catalogue.count('Business', 1) }));
    expect(rows()).toHaveLength(1);
    fireEvent.click(screen.getByRole('button', { name: en.catalogue.all(3) }));
    type(en.catalogue.search, 'mqtt');
    expect(rows()).toHaveLength(1);
    type(en.catalogue.search, 'nothing like it');
    expect(screen.getByText(en.catalogue.none)).toBeTruthy();
    type(en.catalogue.search, '');
    // Untick OPC UA, tick SAP: only SAP is installed (MQTT already is).
    fireEvent.click(suggested());
    expect(suggested().getAttribute('aria-pressed')).toBe('false');
    expect(suggested().querySelector('.tick[data-on="true"]')).toBeNull();
    fireEvent.click(within(list()).getByRole('option', { name: /native-sap/u }));
    fireEvent.click(screen.getByRole('button', { name: t.connect.go }));
    expect(await screen.findByRole('heading', { name: t.site.title })).toBeTruthy();
    const installs = fake.calls.filter((c) => c.path === '/v1/first-run/plugins' && Array.isArray(c.body.install));
    expect(installs.map((c) => c.body.install)).toEqual([['native-sap']]);
    expect(installs[0]?.token).toBe(`Bearer ${TOKEN}`);
    // The first run ends after the install, not before.
    const order = fake.calls.map((c) => c.path).filter((p) => p === '/v1/first-run/finish' || p === '/v1/first-run/plugins');
    expect(order[order.length - 1]).toBe('/v1/first-run/finish');
  });

  it('a connector that is not installed stays on the page with its reason; Go on ends the first run', async () => {
    const card = (id: string) => ({ id, version: '1.0.0', group: 'plant', description: `${id} line`, icon: ['M2 2h4'], tags: ['Plant'], ticked: true, installed: false });
    const { fake } = box({
      ...ready,
      '/v1/first-run/plugins': (body) => (Array.isArray(body.install)
        ? { status: 202, body: { job: '7', done: true, results: [{ id: 'native-opcua', result: 'installed' }, { id: 'native-postgres', result: 'failed', reason: 'the program file cannot be copied' }] } }
        : { status: 200, body: { plugins: [card('native-opcua'), card('native-postgres')] } }),
      'look:setup_draft': ok(nothing),
    });
    await screen.findByRole('heading', { name: t.signIn.title });
    type(en.password.name, 'Anna');
    type(en.password.password, 'correct horse battery');
    fireEvent.click(screen.getByRole('button', { name: en.password.submit }));
    fireEvent.click(await screen.findByRole('button', { name: t.recovery.make }));
    await screen.findByText(KEY);
    fireEvent.click(screen.getByLabelText(t.recovery.stored));
    fireEvent.click(screen.getByRole('button', { name: t.next }));
    await screen.findByRole('heading', { name: t.connect.title });
    fireEvent.click(screen.getByRole('button', { name: t.connect.go }));
    expect(await screen.findByText(t.connect.notAll)).toBeTruthy();
    expect(screen.getByText(`${en.plugins.outcome.failed}: the program file cannot be copied`)).toBeTruthy();
    expect(screen.getByText(en.plugins.outcome.installed)).toBeTruthy();
    // Not ended while the person reads why.
    expect(fake.calls.some((c) => c.path === '/v1/first-run/finish')).toBe(false);
    fireEvent.click(screen.getByRole('button', { name: t.connect.goAnyway }));
    expect(await screen.findByRole('heading', { name: t.site.title })).toBeTruthy();
    expect(fake.calls.some((c) => c.path === '/v1/first-run/finish')).toBe(true);
  });

  it('a box that offers no connectors says so, records that none was chosen, then ends the first run', async () => {
    const { fake } = box({ ...ready, 'look:setup_draft': ok(nothing) });
    await toStepThree();
    expect(fake.calls.some((c) => c.path === '/v1/first-run/plugins' && Array.isArray(c.body.install) && c.body.install.length === 0)).toBe(true);
    expect(fake.calls.some((c) => c.path === '/v1/first-run/finish')).toBe(true);
    expect(screen.queryByRole('heading', { name: t.connect.title })).toBeNull();
  });

  it('step 3 shows what the set-up form found, and the Ask start opens the Ask panel on the form', async () => {
    box({ ...ready, 'look:setup_draft': ok(press) });
    await toStepThree();
    expect(await screen.findByText(t.site.foundSource('press-1', 2))).toBeTruthy();
    expect(screen.queryByText(t.site.nothingFound)).toBeNull();
    fireEvent.click(screen.getByRole('radio', { name: new RegExp(t.site.ask) }));
    fireEvent.click(screen.getByRole('button', { name: t.site.go }));
    await screen.findByRole('navigation', { name: en.nav.label });
    expect(window.location.hash).toBe('#/setup');
    expect(await screen.findByRole('complementary', { name: en.ask })).toBeTruthy();
  });

  it('Later goes to the plant view without the set-up form', async () => {
    box({ ...ready, 'look:setup_draft': ok(nothing) });
    await toStepThree();
    fireEvent.click(screen.getByRole('button', { name: t.site.later }));
    await screen.findByRole('navigation', { name: en.nav.label });
    expect(window.location.hash).toBe('#/');
  });

  it('step 3 links to Settings › Ask to choose who answers Ask', async () => {
    box({ ...ready, 'look:setup_draft': ok(nothing), 'look:ask_setup': ok(askOff), 'look:viewer': ok({ person: 'Anna', role: 'admin', roles: ['admin'] }) });
    await toStepThree();
    expect(screen.getByText(t.site.askProvider, { exact: false })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: t.site.askChoose }));
    await screen.findByRole('navigation', { name: en.nav.label });
    expect(window.location.hash).toBe('#/settings?section=ask');
    expect(await screen.findByText('No Ask provider is set up')).toBeTruthy();
  });

  it('says why a step was refused, in plant words', async () => {
    box({
      '/v1/first-run': ok({ step: 'admin', code_required: true }),
      '/v1/first-run/admin': refuse(429, 'locked'),
    });
    await screen.findByRole('heading', { name: t.admin.title });
    type(t.admin.code, '4821-7736');
    type(t.admin.name, 'Anna');
    type(t.admin.password, 'correct horse battery');
    fireEvent.click(screen.getByRole('button', { name: t.next }));
    expect(await screen.findByText(t.refused('locked'))).toBeTruthy();
    expect(t.refused('a word Kyubi never sends')).toBe(t.refused('unavailable'));
  });

  it('a browser closed after the first step signs in and goes on at the recovery key', async () => {
    box({
      '/v1/first-run': ok({ step: 'recovery', code_required: true }),
      '/v1/login': ok({ token: TOKEN, name: 'Anna' }),
      '/v1/first-run/recovery': ok({ key: KEY }),
    });
    expect(await screen.findByRole('heading', { name: t.signIn.title })).toBeTruthy();
    type(en.password.name, 'Anna');
    type(en.password.password, 'correct horse battery');
    fireEvent.click(screen.getByRole('button', { name: en.password.submit }));
    fireEvent.click(await screen.findByRole('button', { name: t.recovery.make }));
    expect(await screen.findByText(KEY)).toBeTruthy();
  });

  it('issues the recovery key only on a click, once, and a remount keeps the key shown', async () => {
    let issued = 0;
    const fake = fakeEngine({
      'look:screens': ok(settings), 'look:sources': ok(sources),
      '/v1/first-run': ok({ step: 'recovery', code_required: true }),
      '/v1/login': ok({ token: TOKEN, name: 'Anna' }),
      '/v1/first-run/recovery': () => { issued += 1; return { status: 200, body: { key: `${KEY}-${String(issued)}` } }; },
    });
    // StrictMode mounts, unmounts and mounts every component again: a remount.
    render(<StrictMode><App fetcher={fake.fetcher} now={() => NOW} /></StrictMode>);
    await screen.findByRole('heading', { name: t.signIn.title });
    type(en.password.name, 'Anna');
    type(en.password.password, 'correct horse battery');
    fireEvent.click(screen.getByRole('button', { name: en.password.submit }));
    const make = await screen.findByRole('button', { name: t.recovery.make });
    expect(issued).toBe(0);
    fireEvent.click(make);
    expect(await screen.findByText(`${KEY}-1`)).toBeTruthy();
    await new Promise((settle) => { setTimeout(settle, 50); });
    expect(issued).toBe(1);
    expect(screen.queryByRole('button', { name: t.recovery.make })).toBeNull();
    expect(screen.getByText(`${KEY}-1`)).toBeTruthy();
  });

  it('a box set up in the browser signs in with name and password, a token still works', async () => {
    const { fake } = box({
      '/v1/first-run': refuse(410, 'finished'),
      '/v1/login': (body) => (body.password === 'correct horse battery' ? { status: 200, body: { token: TOKEN, name: 'Anna' } } : { status: 401, body: { error: 'wrong_sign_in', message: '' } }),
    });
    expect(await screen.findByRole('heading', { name: en.password.title })).toBeTruthy();
    type(en.password.name, 'Anna');
    type(en.password.password, 'wrong password');
    fireEvent.click(screen.getByRole('button', { name: en.password.submit }));
    expect(await screen.findByText(t.refused('wrong_sign_in'))).toBeTruthy();
    type(en.password.password, 'correct horse battery');
    fireEvent.click(screen.getByRole('button', { name: en.password.submit }));
    await screen.findByRole('navigation', { name: en.nav.label });
    expect(fake.calls.at(-1)?.token).toBe(`Bearer ${TOKEN}`);
  });

  it.each(['#/first-run', '#/login'])('the installer opens %s on a box already set up: the name and password sign-in', async (hash) => {
    window.location.hash = hash;
    box({ '/v1/first-run': refuse(410, 'finished') });
    expect(await screen.findByRole('heading', { name: en.password.title })).toBeTruthy();
    expect(screen.getByLabelText(en.password.name)).toBeTruthy();
    expect(screen.getByLabelText(en.password.password)).toBeTruthy();
  });

  it('takes the one-time code in a plain visible field, with its printed format', async () => {
    box({ '/v1/first-run': ok({ step: 'admin', code_required: true }) });
    const field = await screen.findByLabelText(t.admin.code);
    expect(field.getAttribute('type')).toBe('text');
    expect(field.getAttribute('autocomplete')).toBe('one-time-code');
    expect(field.getAttribute('placeholder')).toBe(t.admin.codeFormat);
  });

  it('while the service starts it says so and asks again, never offering the token login', async () => {
    let answers = 0;
    box({
      '/v1/first-run': () => {
        answers += 1;
        return answers < 2 ? { status: 503, body: { error: 'unavailable', message: '' } } : { status: 200, body: { step: 'admin', code_required: true } };
      },
    });
    expect(await screen.findByRole('heading', { name: t.starting })).toBeTruthy();
    expect(screen.queryByLabelText(en.login.token)).toBeNull();
    expect(await screen.findByRole('heading', { name: t.admin.title }, { timeout: 5000 })).toBeTruthy();
    expect(screen.queryByLabelText(en.login.token)).toBeNull();
  });

  it('no answer at all is a starting box too, not the token login', async () => {
    box({ '/v1/first-run': () => 'unreachable' });
    expect(await screen.findByRole('heading', { name: t.starting })).toBeTruthy();
    expect(screen.queryByLabelText(en.login.token)).toBeNull();
  });

  it('offers the token login when the box was not set up in the browser', async () => {
    box({});
    expect(await screen.findByLabelText(en.login.token)).toBeTruthy();
    expect(screen.queryByText(en.password.usePassword)).toBeNull();
  });

  it('can switch between password and token', async () => {
    box({ '/v1/first-run': refuse(410, 'finished') });
    fireEvent.click(await screen.findByRole('button', { name: en.password.useToken }));
    expect(screen.getByLabelText(en.login.token)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: en.password.usePassword }));
    expect(screen.getByLabelText(en.password.name)).toBeTruthy();
  });
});
