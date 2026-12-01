import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { fakeEngine, ok, refuse } from '../../test/fakeEngine';
import { App } from '../../app/App';
import { SetPassword, codeInHash } from './SetPassword';

const t = en.setPassword;
const CODE = 'K7QF-2M9X-TR4C-8HJW';
const PASSWORD = 'a brand new password';
/** The box's people settings, as the page reads them. */
const RULES = { '/v1/people/rules': ok({ password_chars: 12 }) };
const redeems = (fake: ReturnType<typeof fakeEngine>) => fake.calls.filter((c) => c.path === '/v1/people/redeem');

function open(hash: string) {
  window.history.replaceState(null, '', `/${hash}`);
}

beforeEach(() => { window.sessionStorage.clear(); });
afterEach(() => { open('#/'); });

async function fill(user: ReturnType<typeof userEvent.setup>, password = PASSWORD) {
  await user.type(screen.getByLabelText(t.password), password);
}

describe('Set password', () => {
  it('reads the code from the link and takes it out of the address and the history at once', async () => {
    open(`#/set-password/${CODE}`);
    render(<SetPassword fetcher={fakeEngine(RULES).fetcher} onSigned={() => undefined} />);
    await waitFor(() => { expect(window.location.hash).toBe('#/set-password'); });
    expect(window.location.href).not.toContain(CODE);
    // The link asks for one field: the password. No code field.
    expect(screen.queryByLabelText(t.code)).toBeNull();
    expect(screen.getByLabelText(t.password)).toHaveProperty('type', 'password');
  });

  it('ready: the button waits for 12 characters and says why', async () => {
    open(`#/set-password/${CODE}`);
    const user = userEvent.setup();
    render(<SetPassword fetcher={fakeEngine(RULES).fetcher} onSigned={() => undefined} />);
    const submit = screen.getByRole('button', { name: t.submit });
    expect(submit).toHaveProperty('disabled', true);
    await waitFor(() => { expect(document.getElementById('set-password-why')?.textContent).toBe(t.why([t.needs.password(12)])); });
    await fill(user, 'short');
    expect(submit).toHaveProperty('disabled', true);
    await fill(user, ' and long enough now');
    expect(submit).toHaveProperty('disabled', false);
  });

  it('the shortest password is the box\'s own setting, not a number of the page', async () => {
    open(`#/set-password/${CODE}`);
    const user = userEvent.setup();
    render(<SetPassword fetcher={fakeEngine({ '/v1/people/rules': ok({ password_chars: 20 }) }).fetcher} onSigned={() => undefined} />);
    expect(await screen.findByText(t.passwordHelp(20))).toBeTruthy();
    const submit = screen.getByRole('button', { name: t.submit });
    await fill(user, 'sixteen chars ok');
    expect(submit).toHaveProperty('disabled', true);
    expect(document.getElementById('set-password-why')?.textContent).toBe(t.why([t.needs.password(20)]));
    await fill(user, ' and more');
    expect(submit).toHaveProperty('disabled', false);
  });

  it('a box that does not say its rule checks the password itself: any password can be sent', async () => {
    open(`#/set-password/${CODE}`);
    const user = userEvent.setup();
    const fake = fakeEngine({ '/v1/people/redeem': refuse(400, 'bad_password') });
    render(<SetPassword fetcher={fake.fetcher} onSigned={() => undefined} />);
    await waitFor(() => { expect(fake.calls.some((c) => c.path === '/v1/people/rules')).toBe(true); });
    await fill(user, 'short');
    await user.click(screen.getByRole('button', { name: t.submit }));
    expect((await screen.findByRole('alert')).textContent).toBe(t.refused('bad_password'));
  });

  it('Show reveals the password and Hide covers it again', async () => {
    open(`#/set-password/${CODE}`);
    const user = userEvent.setup();
    render(<SetPassword fetcher={fakeEngine(RULES).fetcher} onSigned={() => undefined} />);
    await user.click(screen.getByRole('button', { name: t.show }));
    expect(screen.getByLabelText(t.password)).toHaveProperty('type', 'text');
    await user.click(screen.getByRole('button', { name: t.hide }));
    expect(screen.getByLabelText(t.password)).toHaveProperty('type', 'password');
  });

  it('working then done: sends the code and password once, signs in, and clears the password', async () => {
    open(`#/set-password/${CODE}`);
    const user = userEvent.setup();
    const fake = fakeEngine({ ...RULES, '/v1/people/redeem': ok({ token: 'session', name: 'Anna' }) });
    let signed = '';
    render(<SetPassword fetcher={fake.fetcher} onSigned={(s) => { signed = s.token; }} />);
    await fill(user);
    await user.click(screen.getByRole('button', { name: t.submit }));
    await waitFor(() => { expect(signed).toBe('session'); });
    expect(redeems(fake)).toHaveLength(1);
    expect(redeems(fake)[0]?.body).toEqual({ code: CODE, password: PASSWORD });
    expect(screen.getByRole('status').textContent).toBe(t.done);
    expect(document.body.textContent).not.toContain(PASSWORD);
  });

  it('with no code in the address the person types it', async () => {
    open('#/set-password');
    const user = userEvent.setup();
    const fake = fakeEngine({ ...RULES, '/v1/people/redeem': ok({ token: 'session', name: 'Anna' }) });
    render(<SetPassword fetcher={fake.fetcher} onSigned={() => undefined} />);
    expect(screen.getByRole('button', { name: t.submit })).toHaveProperty('disabled', true);
    await user.type(screen.getByLabelText(t.code), CODE);
    await fill(user);
    await user.click(screen.getByRole('button', { name: t.submit }));
    await waitFor(() => { expect(redeems(fake)).toHaveLength(1); });
    expect(redeems(fake)[0]?.body).toEqual({ code: CODE, password: PASSWORD });
  });

  it.each([
    ['code_expired', 410],
    ['code_used', 410],
    ['code_ended', 410],
  ])('refused %s: its own sentence, the form is gone, and it says to ask for a new link', async (word, status) => {
    open(`#/set-password/${CODE}`);
    const user = userEvent.setup();
    render(<SetPassword fetcher={fakeEngine({ ...RULES, '/v1/people/redeem': refuse(status, word) }).fetcher} onSigned={() => undefined} />);
    await fill(user);
    await user.click(screen.getByRole('button', { name: t.submit }));
    expect((await screen.findByRole('alert')).textContent).toBe(t.refused(word));
    expect(screen.queryByLabelText(t.password)).toBeNull();
    expect(screen.getByText(t.askAgain)).toBeTruthy();
  });

  it('refused by a limit: the sentence, the form stays, and a later try is possible', async () => {
    open(`#/set-password/${CODE}`);
    const user = userEvent.setup();
    let answers = 0;
    const fake = fakeEngine({ ...RULES, '/v1/people/redeem': () => { answers += 1; return answers === 1 ? { status: 429, body: { error: 'too_many_codes', message: '' } } : { status: 200, body: { token: 's', name: 'Anna' } }; } });
    let signed = '';
    render(<SetPassword fetcher={fake.fetcher} onSigned={(s) => { signed = s.token; }} />);
    await fill(user);
    await user.click(screen.getByRole('button', { name: t.submit }));
    expect((await screen.findByRole('alert')).textContent).toBe(t.refused('too_many_codes'));
    await user.click(screen.getByRole('button', { name: t.submit }));
    await waitFor(() => { expect(signed).toBe('s'); });
  });

  it('a wrong typed code can be corrected', async () => {
    open('#/set-password');
    const user = userEvent.setup();
    render(<SetPassword fetcher={fakeEngine({ ...RULES, '/v1/people/redeem': refuse(401, 'code_not_right') }).fetcher} onSigned={() => undefined} />);
    await user.type(screen.getByLabelText(t.code), CODE);
    await fill(user);
    await user.click(screen.getByRole('button', { name: t.submit }));
    expect((await screen.findByRole('alert')).textContent).toBe(t.refused('code_not_right'));
    expect(screen.getByLabelText(t.code)).toBeTruthy();
  });

  it('an unreachable box is said as such', async () => {
    open(`#/set-password/${CODE}`);
    const user = userEvent.setup();
    render(<SetPassword fetcher={fakeEngine({ ...RULES, '/v1/people/redeem': () => 'unreachable' }).fetcher} onSigned={() => undefined} />);
    await fill(user);
    await user.click(screen.getByRole('button', { name: t.submit }));
    expect((await screen.findByRole('alert')).textContent).toBe(t.refused('unreachable'));
  });

  it('a code with a bad escape in the address is no code', () => {
    expect(codeInHash('#/set-password/%E0%A4%A')).toBe('');
    expect(codeInHash('#/other')).toBe('');
    expect(codeInHash(`#/set-password/${CODE}`)).toBe(CODE);
  });
});

describe('Set password in the app', () => {
  it('shows before any sign-in, and after it opens the app at Home with the new session', async () => {
    open(`#/set-password/${CODE}`);
    const user = userEvent.setup();
    const fake = fakeEngine({
      ...RULES,
      '/v1/people/redeem': ok({ token: 'session', name: 'Anna' }),
      '/v1/first-run': refuse(410, 'finished'),
    });
    render(<App fetcher={fake.fetcher} />);
    await screen.findByRole('heading', { name: t.title });
    await fill(user);
    await user.click(screen.getByRole('button', { name: t.submit }));
    await waitFor(() => { expect(window.location.hash).toBe('#/'); });
    await waitFor(() => { expect(fake.calls.some((c) => c.token === 'Bearer session')).toBe(true); });
  });
});
