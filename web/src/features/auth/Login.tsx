import { useState } from 'react';
import { Client, Refused, Unreachable, type Fetch } from '../../api/client';
import type { ScreenSettings } from '../../api/types';
import { Banner } from '../../components/Banner';
import { Brand } from '../../components/Brand';
import { TextField } from '../../components/TextField';
import { formText, useFilled, type Submitted } from '../../components/useFilled';
import { en } from '../../strings/en';
import { PasswordForm } from './FirstRun';

/** The token form's one field, by name. */
const TOKEN_FIELDS = ['token'] as const;

export interface Session {
  readonly client: Client;
  readonly settings: ScreenSettings;
}

/**
 * One local login. A box set up in the browser signs in with the admin's name and password; a
 * front door token works everywhere. Either way a good login also brings the screen numbers.
 */
export function Login({ onLogin, onAuthenticated, onRefused, fetcher, passwords = false }: { readonly onLogin: (session: Session, token: string) => void; readonly onAuthenticated: (token: string) => void; readonly onRefused?: (() => void) | undefined; readonly fetcher?: Fetch | undefined; readonly passwords?: boolean | undefined }) {
  const [withPassword, setWithPassword] = useState(passwords);
  // Filled as the page shows it, autofill included: never from React state alone.
  const { ref: tokenForm, filled } = useFilled(TOKEN_FIELDS);
  const [state, setState] = useState<'idle' | 'checking' | 'refused' | 'unreachable'>('idle');
  const submit = (event: Submitted) => {
    event.preventDefault();
    const token = formText(event.currentTarget, 'token');
    setState('checking');
    const client = new Client(token.trim(), fetcher);
    client
      .screens()
      .then((settings) => {
        onLogin({ client, settings }, token.trim());
      })
      .catch((error: unknown) => {
        setState(error instanceof Unreachable ? 'unreachable' : error instanceof Refused ? 'refused' : 'refused');
      });
  };
  if (withPassword) {
    return (
      <main className="login">
        <p className="brand-head"><Brand named hero /></p>
        <section className="panel" aria-labelledby="login-title">
          <div className="panel-head">
            <h1 id="login-title" className="h3">{en.password.title}</h1>
          </div>
          <div className="panel-body">
            <PasswordForm
              fetcher={fetcher}
              onSigned={(signed) => { onAuthenticated(signed.token); }}
              onRefused={onRefused}
            />
            <button type="button" className="linkish" onClick={() => { setWithPassword(false); }}>{en.password.useToken}</button>
          </div>
        </section>
      </main>
    );
  }
  return (
    <main className="login">
      <p className="brand-head"><Brand named hero /></p>
      {state === 'unreachable' ? (
        <Banner tone="fault" title={en.unreachable.title}>
          <p>{en.unreachable.body}</p>
        </Banner>
      ) : null}
      <form ref={tokenForm} className="panel" onSubmit={submit} aria-labelledby="login-title">
        <div className="panel-head">
          <h1 id="login-title" className="h3">
            {en.login.title}
          </h1>
        </div>
        <div className="panel-body">
          <p className="help">{en.login.explain}</p>
          <TextField id="token" name="token" label={en.login.token} type="password" autoComplete="current-password" required />
          {state === 'refused' ? <p role="alert">{en.login.refused}</p> : null}
          <div className="acts">
            <button type="submit" className="btn" disabled={state === 'checking' || !filled.has('token')} aria-describedby={filled.has('token') ? undefined : 'token-needed'}>
              {state === 'checking' ? en.login.checking : en.login.submit}
            </button>
            {/* A disabled action says why (review 2026-11-29). */}
            {filled.has('token') ? null : <span id="token-needed" className="help">{en.login.needsToken}</span>}
          </div>
          {passwords ? <button type="button" className="linkish" onClick={() => { setWithPassword(true); }}>{en.password.usePassword}</button> : null}
        </div>
      </form>
    </main>
  );
}
