import { useEffect, useMemo, useState, useSyncExternalStore } from 'react';
import { Client, type Fetch } from '../api/client';
import { Banner } from '../components/Banner';
import { EmptyState } from '../components/EmptyState';
import { Nav, type NavItem } from '../components/Nav';
import { Panel } from '../components/Panel';
import { ScreenHeader } from '../components/ScreenHeader';
import { Login, type Session } from '../features/auth/Login';
import { en } from '../strings/en';
import { EngineContext, type Engine } from './engine';
import { reach, type Reach } from './reach';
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

const systemClock = () => Date.now();

/** Across every screen: Kyubi is not answering, since when, and that nothing shown is live. */
function NoAnswer({ reachability }: { readonly reachability: Reach }) {
  const lost = useSyncExternalStore(reachability.subscribe, reachability.snapshot);
  return lost === null ? null : (
    <Banner tone="fault" title={en.unreachable.title}>
      <p>{en.unreachable.body}</p>
      {lost.lastAnswer === null ? null : <p className="help">{en.unreachable.since(lost.lastAnswer, lost.at)}</p>}
    </Banner>
  );
}

export interface AppProps {
  readonly fetcher?: Fetch | undefined;
  /** The page's one clock; tests inject a fixed one. */
  readonly now?: (() => number) | undefined;
}

export function App({ fetcher, now = systemClock }: AppProps) {
  const [session, setSession] = useState<Session | null>(null);
  const [reachability] = useState(reach);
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

  const engine = useMemo<Engine | null>(
    () =>
      session === null
        ? null
        : {
            client: session.client,
            settings: session.settings,
            now,
            answered: reachability.answered,
            lost: () => {
              reachability.lost(now());
            },
          },
    [session, now, reachability],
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
  const item = (s: (typeof screens)[number]): NavItem => ({ id: s.id, label: en.nav[s.id], href: s.route, icon: icon(s), state: s.Screen === null ? 'later' : 'ready' });
  const Screen = entry.Screen;
  return (
    <EngineContext.Provider value={engine}>
      <div className="shell">
        <Nav
          label={en.nav.label}
          current={entry.id}
          items={screens.filter((s) => s.placement === 'top').map(item)}
          end={screens.filter((s) => s.placement === 'end').map(item)}
        >
          <button
            type="button"
            className="rail-action"
            onClick={() => {
              remember(null);
              setSession(null);
            }}
          >
            {en.login.logout}
          </button>
        </Nav>
        <main id="view">
          <NoAnswer reachability={reachability} />
          {Screen === null ? (
            <>
              <ScreenHeader key={entry.id} title={en.nav[entry.id]} />
              <Panel title={en.notInVersion.title}>
                <EmptyState text={en.notInVersion.body} />
              </Panel>
            </>
          ) : (
            <Screen key={entry.id} />
          )}
          <details className="ask-region"><summary>{en.ask}</summary><Panel title={en.ask}><EmptyState text={en.unavailable} /></Panel></details>
        </main>
      </div>
    </EngineContext.Provider>
  );
}
