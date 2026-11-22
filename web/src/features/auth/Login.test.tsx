import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { fakeEngine, ok, settings } from '../../test/fakeEngine';
import { Login } from './Login';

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
    render(<Login passwords fetcher={fake.fetcher} onLogin={(_, token) => { logged = token; }} />);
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
    render(<Login fetcher={fake.fetcher} onLogin={(_, token) => { logged = token; }} />);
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
    render(<Login fetcher={fake.fetcher} onLogin={() => undefined} />);
    const submit = screen.getByRole('button', { name: en.login.submit });
    await userEvent.type(screen.getByLabelText(en.login.token), '   ');
    expect(submit).toHaveProperty('disabled', true);
    await userEvent.type(screen.getByLabelText(en.login.token), 'x');
    expect(submit).toHaveProperty('disabled', false);
  });
});
