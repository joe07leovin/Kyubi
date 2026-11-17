import { useCallback, useEffect, useMemo, useState } from 'react';
import { Client, type Fetch } from '../api/client';
import { Banner } from '../components/Banner';
import { EmptyState } from '../components/EmptyState';
import { Nav } from '../components/Nav';
import { Panel } from '../components/Panel';
import { Login, type Session } from '../features/auth/Login';
import { en } from '../strings/en';
import { EngineContext, type Engine } from './engine';
import { icon, screenFor, screens } from './registry';

const TOKEN_KEY = 'kyubi.front-door';

function remembered(): string | null {
  try {
    return window.sessionStorage.getItem(TOKEN_KEY);
  } catch {
    return null;
  }
}

function remember(token: string | null) {
  try {
    if (token === null) {
      window.sessionStorage.removeItem(TOKEN_KEY);
    } else {
      window.sessionStorage.setItem(TOKEN_KEY, token);
    }
  } catch {
    // A tab that cannot keep the token asks for it again after a reload.
  }
}

function useHash(): string {
  const [hash, setHash] = useState(window.location.hash === '' ? '#/' : window.location.hash);
  useEffect(() => {
    const changed = () => {
      setHash(window.location.hash === '' ? '#/' : window.location.hash);
    };
    window.addEventListener('hashchange', changed);
    return () => {
      window.removeEventListener('hashchange', changed);
    };
  }, []);
  return hash;
}

export function App({ fetcher }: { readonly fetcher?: Fetch | undefined }) {
  const [session, setSession] = useState<Session | null>(null);
  const [reachable, setReachable] = useState(true);
  const [lastAnswer, setLastAnswer] = useState<number | null>(null);
  const hash = useHash();

  useEffect(() => {
    const token = remembered();
    if (token === null) {
      return;
    }
    const client = new Client(token, fetcher);
    client
      .screens()
      .then((settings) => {
        setSession({ client, settings });
      })
      .catch(() => {
        remember(null);
      });
  }, [fetcher]);

  const answered = useCallback((at: number) => {
    setReachable(true);
    setLastAnswer(at);
  }, []);
  const lost = useCallback(() => {
    setReachable(false);
  }, []);
  const engine = useMemo<Engine | null>(
    () => (session === null ? null : { client: session.client, settings: session.settings, answered, lost }),
    [session, answered, lost],
  );

  if (engine === null) {
    return (
      <Login
        fetcher={fetcher}
        onLogin={(next, token) => {
          remember(token);
          setSession(next);
        }}
      />
    );
  }
  const entry = screenFor(hash);
  const item = (s: (typeof screens)[number]) => ({ id: s.id, label: en.nav[s.id], href: s.route, icon: icon(s) });
  const Screen = entry.Screen;
  return (
    <EngineContext.Provider value={engine}>
      <div className="shell">
        <Nav
          label={en.nav.label}
          current={entry.id}
          items={screens.filter((s) => s.placement === 'top').map(item)}
          end={screens.filter((s) => s.placement === 'end').map(item)}
        />
        <main id="view">
          {reachable ? null : (
            <Banner tone="fault" title={en.unreachable.title}>
              <p>{en.unreachable.body}</p>
              {lastAnswer === null ? null : <p className="help">{en.unreachable.since(lastAnswer)}</p>}
            </Banner>
          )}
          {Screen === null ? (
            <Panel title={en.notInVersion.title}>
              <EmptyState text={en.notInVersion.body} />
            </Panel>
          ) : (
            <Screen />
          )}
          <div className="acts">
            <button
              type="button"
              className="btn-2"
              onClick={() => {
                remember(null);
                setSession(null);
              }}
            >
              {en.login.logout}
            </button>
          </div>
        </main>
      </div>
    </EngineContext.Provider>
  );
}
