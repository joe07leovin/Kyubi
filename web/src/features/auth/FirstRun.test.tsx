import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { StrictMode } from 'react';
import { beforeEach, describe, expect, it } from 'vitest';
import { App } from '../../app/App';
import { asCode } from './FirstRun';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import type { SetupDraftView } from '../../api/types';
import { fakeEngine, ok, refuse, settings, type Handler } from '../../test/fakeEngine';
import { askOff, NOW, sources } from '../../test/samples';

const t = en.firstRun;
const KEY = 'K7QF-2M9X-VR4D-8HTL-PW3C';
const TOKEN = 'session-token';
const point = (address: string) => ({ channel: { address, encoding: 'u16' }, name: null, group: null, path: [], details: {} });
const draft = (sources: SetupDraftView['draft']['sources']): SetupDraftView => ({ view: 'draft-1', draft: { site_name: null, schema: null, site_levels: {}, template: null, stack: [], sources, outputs: [], parts: {}, signed: null, changed: null } });
const nothing = draft([]);
const press = draft([{ id: 'press-1', adapter: 'reader', version: '1.0.0', values: {}, secrets: {}, points: [], found: [point('D:100'), point('D:101')], test: null, replaces: false, certificates: {} }]);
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
  await screen.findByText(KEY);
  fireEvent.click(screen.getByLabelText(t.recovery.stored));
  fireEvent.click(screen.getByRole('button', { name: t.next }));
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

describe('the one-time code as typed', () => {
  it('takes the digits, with or without the dash, and shows the printed form', () => {
    expect(asCode('12345678', 8)).toBe('1234-5678');
    expect(asCode('1234-5678', 8)).toBe('1234-5678');
    expect(asCode(' 1234 5678 9', 8)).toBe('1234-5678');
    expect(asCode('1234', 8)).toBe('1234');
    expect(asCode('12345', 8)).toBe('1234-5');
    expect(asCode('123456', 6)).toBe('123-456');
    expect(asCode('12-34', null)).toBe('12-34');
  });
});

describe('First run', () => {
  it('paints the starting state before discovery answers', () => {
    box({ '/v1/first-run': () => 'hang' });
    expect(screen.getByRole('heading', { name: t.starting })).toBeTruthy();
    expect(screen.getByRole('status').textContent).toBe(t.startingExplain);
  });

  it('reopens the workspace after a failed wizard handoff without repeating sign-in or setup', async () => {
    let screens = 0;
    const { fake } = box({
      ...ready,
      'look:setup_draft': ok(nothing),
      'look:screens': () => {
        screens += 1;
        return screens === 1 ? 'unreachable' : { status: 200, body: settings };
      },
    });
    await toStepThree();
    fireEvent.click(screen.getByRole('button', { name: t.site.later }));
    fireEvent.click(await screen.findByRole('button', { name: en.login.retryOpen }));
    await screen.findByRole('navigation', { name: en.nav.label });
    expect(fake.calls.filter((call) => call.path === '/v1/login')).toHaveLength(1);
    expect(fake.calls.filter((call) => call.path === '/v1/first-run/finish')).toHaveLength(1);
    expect(screens).toBe(2);
  });
  it('the shortest password is the first run setting, read from the box', async () => {
    box({ '/v1/first-run': ok({ step: 'admin', code_required: true, code_digits: 8, password_chars: 16 }) });
    expect(await screen.findByText(t.admin.passwordHelp(16))).toBeTruthy();
    type(t.admin.code, '1111-2222');
    type(t.admin.name, 'Anna');
    type(t.admin.password, 'fifteen chars!!');
    expect(screen.getByRole('button', { name: t.next })).toHaveProperty('disabled', true);
    type(t.admin.password, 'sixteen chars ok');
    expect(screen.getByRole('button', { name: t.next })).toHaveProperty('disabled', false);
  });
  it('makes the admin, shows the recovery key once, needs "stored", then hands over to the set-up form', async () => {
    let tries = 0;
    const { fake, container } = box({
      '/v1/first-run': ok({ step: 'admin', code_required: true, code_digits: 8, password_chars: 12 }),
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
    expect(await screen.findByText(t.why.needs([t.why.code, t.why.name, t.why.password(12)]))).toBeTruthy();
    type(t.admin.code, '1111-2222');
    type(t.admin.name, 'Anna');
    type(t.admin.password, 'too short');
    // Too short: said under the field, and the way on stays closed.
    expect(screen.getByText(t.admin.passwordHelp(12)).getAttribute('role')).toBe('alert');
    expect(next()).toHaveProperty('disabled', true);
    expect(screen.getByText(t.why.needs([t.why.password(12)]))).toBeTruthy();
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
    expect(await screen.findByText(KEY)).toBeTruthy();
    expect(tries).toBe(2);
    expectAccessible(container);
    // Not stored yet: no way on, and it says so.
    expect(next()).toHaveProperty('disabled', true);
    expect(screen.getByText(t.why.needs([t.why.stored]))).toBeTruthy();
    expect(screen.getByText(en.shell.brand)).toBeTruthy();
    fireEvent.click(screen.getByLabelText(t.recovery.stored));
    fireEvent.click(next());
    // No adapter step (the installer installed them): the key stored ends the first run.
    expect(await screen.findByRole('heading', { name: t.site.title })).toBeTruthy();
    expect(screen.queryByRole('heading', { name: 'Choose what to connect' })).toBeNull();
    expect(fake.calls.some((c) => c.path.startsWith('/v1/first-run/plugins'))).toBe(false);
    expect(fake.calls.some((c) => c.path === '/v1/first-run/finish')).toBe(true);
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
    // Set-up opens; it pins its open step in the address once the draft answers (?step=…).
    expect(window.location.hash.split('?')[0]).toBe('#/setup');
    // The session is the admin's, carried to the engine.
    await waitFor(() => { expect(fake.calls.some((c) => c.path === '/v1/look' && c.token === `Bearer ${TOKEN}`)).toBe(true); });
  });

  it('step 3 shows what the set-up form found, and the Ask start opens the Ask panel on the form', async () => {
    box({ ...ready, 'look:setup_draft': ok(press) });
    await toStepThree();
    expect(await screen.findByText(t.site.foundSource('press-1', 2))).toBeTruthy();
    expect(screen.queryByText(t.site.nothingFound)).toBeNull();
    fireEvent.click(screen.getByRole('radio', { name: new RegExp(t.site.ask) }));
    fireEvent.click(screen.getByRole('button', { name: t.site.go }));
    await screen.findByRole('navigation', { name: en.nav.label });
    // Set-up opens; it pins its open step in the address once the draft answers (?step=…).
    expect(window.location.hash.split('?')[0]).toBe('#/setup');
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
      '/v1/first-run': ok({ step: 'admin', code_required: true, code_digits: 8, password_chars: 12 }),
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
    expect(await screen.findByText(KEY)).toBeTruthy();
  });

  it('shows the recovery key at once, read (never made again) as the step opens, and a remount shows the same key', async () => {
    const reads: string[] = [];
    const fake = fakeEngine({
      'look:screens': ok(settings), 'look:sources': ok(sources),
      '/v1/first-run': ok({ step: 'recovery', code_required: true }),
      '/v1/login': ok({ token: TOKEN, name: 'Anna' }),
      // The engine gives the same key on every read until set-up ends.
      '/v1/first-run/recovery': () => { reads.push(KEY); return { status: 200, body: { key: KEY } }; },
    });
    // StrictMode mounts, unmounts and mounts every component again: a remount.
    render(<StrictMode><App fetcher={fake.fetcher} now={() => NOW} /></StrictMode>);
    await screen.findByRole('heading', { name: t.signIn.title });
    type(en.password.name, 'Anna');
    type(en.password.password, 'correct horse battery');
    fireEvent.click(screen.getByRole('button', { name: en.password.submit }));
    expect(await screen.findByText(KEY)).toBeTruthy();
    // No Show button: the key is there, with Copy and Save as file.
    expect(screen.queryByRole('button', { name: /show the recovery key/iu })).toBeNull();
    expect(screen.getByRole('button', { name: t.recovery.copy })).toBeTruthy();
    expect(screen.getByRole('button', { name: t.recovery.save })).toBeTruthy();
    // Read with GET only, never asked to make a key.
    const asks = fake.calls.filter((c) => c.path === '/v1/first-run/recovery');
    expect(asks.length).toBeGreaterThan(0);
    expect(asks.every((c) => c.method === 'GET')).toBe(true);
    expect(screen.getAllByText(KEY)).toHaveLength(1);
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
    box({ '/v1/first-run': ok({ step: 'admin', code_required: true, code_digits: 8, password_chars: 12 }) });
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
