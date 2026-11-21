import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { App } from '../../app/App';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { fakeEngine, ok, refuse, settings, type Handler } from '../../test/fakeEngine';
import { NOW, sources } from '../../test/samples';

const t = en.firstRun;
const KEY = 'K7QF-2M9X-VR4D-8HTL-PW3C';
const TOKEN = 'session-token';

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
    });
    expect(await screen.findByRole('heading', { name: t.admin.title })).toBeTruthy();
    expect(screen.getByText(t.of(1))).toBeTruthy();
    expectAccessible(container);
    const next = () => screen.getByRole('button', { name: t.next });
    expect(next()).toHaveProperty('disabled', true);
    type(t.admin.code, '1111-2222');
    type(t.admin.name, 'Anna');
    type(t.admin.password, 'too short');
    // Too short: said under the field, and the way on stays closed.
    expect(screen.getByText(t.admin.passwordHelp).getAttribute('role')).toBe('alert');
    expect(next()).toHaveProperty('disabled', true);
    type(t.admin.password, 'correct horse battery');
    fireEvent.click(next());
    expect(await screen.findByText(t.refused('wrong_code'))).toBeTruthy();
    type(t.admin.code, '4821-7736');
    fireEvent.click(next());
    expect(await screen.findByRole('heading', { name: t.recovery.title })).toBeTruthy();
    expect(await screen.findByText(KEY)).toBeTruthy();
    expect(tries).toBe(2);
    expectAccessible(container);
    // Not stored yet: no way on.
    expect(next()).toHaveProperty('disabled', true);
    fireEvent.click(screen.getByLabelText(t.recovery.stored));
    fireEvent.click(next());
    expect(await screen.findByRole('heading', { name: t.site.title })).toBeTruthy();
    const finish = fake.calls.find((c) => c.path === '/v1/first-run/finish');
    expect(finish?.body).toEqual({ stored: true });
    expect(finish?.token).toBe(`Bearer ${TOKEN}`);
    fireEvent.click(screen.getByRole('button', { name: t.site.go }));
    await screen.findByRole('navigation', { name: en.nav.label });
    expect(window.location.hash).toBe('#/setup');
    // The session is the admin's, carried to the engine.
    await waitFor(() => { expect(fake.calls.some((c) => c.path === '/v1/look' && c.token === `Bearer ${TOKEN}`)).toBe(true); });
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
    expect(await screen.findByText(KEY)).toBeTruthy();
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
