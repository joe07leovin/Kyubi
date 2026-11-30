import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { fakeEngine, ok, settings } from '../../test/fakeEngine';
import { Login } from './Login';
import { App } from '../../app/App';

/** What a browser's autofill does: sets the value, no input or change event, and starts the
 *  autofill animation the stylesheet puts on the field. */
function autofill(label: string, value: string) {
  const field = screen.getByLabelText(label);
  if (!(field instanceof HTMLInputElement)) { throw new Error(`${label} is not a field`); }
  act(() => {
    field.value = value;
    field.dispatchEvent(new Event('animationstart', { bubbles: true }));
  });
}

describe('Log in with values the browser filled in', () => {
  it('name and password: the button enables from the page values and the sign-in sends them', async () => {
    const fake = fakeEngine({ '/v1/login': ok({ token: 'session', name: 'Anna' }), 'look:screens': ok(settings) });
    let logged = '';
    render(<Login passwords fetcher={fake.fetcher} onAuthenticated={(token) => { logged = token; }} onLogin={() => undefined} />);
    const submit = screen.getByRole('button', { name: en.password.submit });
    expect(submit).toHaveProperty('disabled', true);
    autofill(en.password.name, 'Anna');
    autofill(en.password.password, 'correct horse battery');
    expect(submit).toHaveProperty('disabled', false);
    await userEvent.click(submit);
    await waitFor(() => { expect(logged).toBe('session'); });
    expect(fake.calls.find((c) => c.path === '/v1/login')?.body).toEqual({ name: 'Anna', password: 'correct horse battery' });
  });

  it('the front door token: enables from the filled field and logs in with it', async () => {
    const fake = fakeEngine({ 'look:screens': ok(settings) });
    let logged = '';
    render(<Login fetcher={fake.fetcher} onAuthenticated={() => undefined} onLogin={(_, token) => { logged = token; }} />);
    const submit = screen.getByRole('button', { name: en.login.submit });
    expect(submit).toHaveProperty('disabled', true);
    autofill(en.login.token, 'good-token');
    expect(submit).toHaveProperty('disabled', false);
    await userEvent.click(submit);
    await waitFor(() => { expect(logged).toBe('good-token'); });
    expect(fake.calls[0]?.token).toBe('Bearer good-token');
  });

  it('typed by a person still works, and blank stays disabled', async () => {
    const fake = fakeEngine({ 'look:screens': ok(settings) });
    render(<Login fetcher={fake.fetcher} onAuthenticated={() => undefined} onLogin={() => undefined} />);
    const submit = screen.getByRole('button', { name: en.login.submit });
    await userEvent.type(screen.getByLabelText(en.login.token), '   ');
    expect(submit).toHaveProperty('disabled', true);
    // A disabled button says why, as its description.
    expect(submit.getAttribute('aria-describedby')).toBe('token-needed');
    expect(document.getElementById('token-needed')?.textContent).toBe(en.login.needsToken);
    await userEvent.type(screen.getByLabelText(en.login.token), 'x');
    expect(submit).toHaveProperty('disabled', false);
    expect(document.getElementById('token-needed')).toBeNull();
  });
});

it('retries a failed workspace handoff with the same password session', async () => {
  window.sessionStorage.clear();
  const fake = fakeEngine({ '/v1/login': ok({ token: 'session', name: 'Anna' }) });
  const screenTokens: (string | null)[] = [];
  let requests = 0;
  render(<App fetcher={(path, init) => {
    if (path === '/v1/first-run') { return Promise.resolve(new Response(null, { status: 410 })); }
    if (path === '/v1/look' && init.body === JSON.stringify({ operation: 'screens' })) {
      screenTokens.push(new Headers(init.headers).get('Authorization'));
      requests += 1;
      if (requests === 1) { return Promise.reject(new Error('session')); }
      return Promise.resolve(Response.json(settings));
    }
    return fake.fetcher(path, init);
  }} />);
  await screen.findByRole('heading', { name: en.password.title });
  autofill(en.password.name, 'Anna');
  autofill(en.password.password, 'correct horse battery');
  await userEvent.click(screen.getByRole('button', { name: en.password.submit }));
  const retry = await screen.findByRole('button', { name: en.login.retryOpen });
  expect(screen.queryByLabelText(en.password.password)).toBeNull();
  expect(screen.getByRole('status').textContent).toBe(en.login.openFailed);
  await userEvent.click(retry);
  await screen.findByRole('navigation', { name: en.nav.label });
  expect(screenTokens).toEqual(['Bearer session', 'Bearer session']);
  expect(fake.calls.filter((call) => call.path === '/v1/login')).toHaveLength(1);
  window.sessionStorage.clear();
});
