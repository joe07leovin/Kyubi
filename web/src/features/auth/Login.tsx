import { useState } from 'react';
import { Client, Refused, Unreachable, type Fetch } from '../../api/client';
import type { ScreenSettings } from '../../api/types';
import { Banner } from '../../components/Banner';
import { en } from '../../strings/en';

export interface Session {
  readonly client: Client;
  readonly settings: ScreenSettings;
}

/** One local login: the front door token. A good token also brings the engine's screen numbers. */
export function Login({ onLogin, fetcher }: { readonly onLogin: (session: Session, token: string) => void; readonly fetcher?: Fetch | undefined }) {
  const [token, setToken] = useState('');
  const [state, setState] = useState<'idle' | 'checking' | 'refused' | 'unreachable'>('idle');
  const submit = (event: { preventDefault: () => void }) => {
    event.preventDefault();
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
  return (
    <main className="login">
      {state === 'unreachable' ? (
        <Banner tone="fault" title={en.unreachable.title}>
          <p>{en.unreachable.body}</p>
        </Banner>
      ) : null}
      <form className="panel" onSubmit={submit} aria-labelledby="login-title">
        <div className="panel-head">
          <h1 id="login-title" className="h3">
            {en.login.title}
          </h1>
        </div>
        <div className="panel-body">
          <p className="help">{en.login.explain}</p>
          <div className="field">
            <label htmlFor="token">{en.login.token}</label>
            <input
              id="token"
              className="input"
              type="password"
              autoComplete="current-password"
              value={token}
              onChange={(e) => {
                setToken(e.target.value);
              }}
              required
            />
          </div>
          {state === 'refused' ? <p role="alert">{en.login.refused}</p> : null}
          <div className="acts">
            <button type="submit" className="btn" disabled={state === 'checking' || token.trim() === ''}>
              {state === 'checking' ? en.login.checking : en.login.submit}
            </button>
          </div>
        </div>
      </form>
    </main>
  );
}
