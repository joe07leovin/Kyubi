import { useEffect, useMemo, useState } from 'react';
import { Client, type Fetch } from '../api/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { AskPanel } from '../components/AskPanel';
import { TopBar } from '../components/TopBar';
import { icons } from './icons';
import { Faults } from './Faults';
import { PreferencesContext, usePreferences } from '../components/Preferences';
import { useViewerPreferences } from './preferences';
import { useLocationHash } from './url';
import { EmptyState } from '../components/EmptyState';
import { Nav, type NavItem } from '../components/Nav';
import { Panel } from '../components/Panel';
import { ScreenHeader } from '../components/ScreenHeader';
import { Login, type Session } from '../features/auth/Login';
import { en } from '../strings/en';
import { EngineContext, usePoll, type Engine } from './engine';
import { useSite } from './site';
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

const systemClock = () => Date.now();


export interface AppProps {
  readonly fetcher?: Fetch | undefined;
  /** The page's one clock; tests inject a fixed one. */
  readonly now?: (() => number) | undefined;
}

export function App({ fetcher, now = systemClock }: AppProps) {
  const [session, setSession] = useState<Session | null>(null);
  const [cache] = useState(() => new QueryClient());
  const preferences = useViewerPreferences();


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
            answered: () => undefined,
            lost: () => undefined,
          },
    [session, now],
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
  return <QueryClientProvider client={cache}><EngineContext.Provider value={engine}><PreferencesContext.Provider value={preferences}><Workspace onLogout={() => { remember(null); cache.clear(); setSession(null); }} /></PreferencesContext.Provider></EngineContext.Provider></QueryClientProvider>;
}
function Workspace({ onLogout }: { readonly onLogout: () => void }) {
  const preferences = usePreferences();
  const { theme, askOpen, setTheme, setAskOpen } = preferences;
  const hash = useLocationHash();
  const [site] = useSite();
  const [viewer] = usePoll((client, signal) => client.viewer(signal), 'viewer');
  const entry = screenFor(hash);
  const item = (s: (typeof screens)[number]): NavItem => ({ id: s.id, label: en.nav[s.id], href: s.route, icon: icon(s), state: s.Screen === null ? 'later' : 'ready', countDescription: s.id === 'approvals' && site.kind === 'ready' ? en.r3.namingReviews(site.data.overview.needs_naming) : undefined, count: s.id === 'approvals' && site.kind === 'ready' ? site.data.overview.needs_naming : undefined });
  const Screen = entry.Screen;
  return (

      <div className={`shell shell-ask-${askOpen ? 'open' : 'closed'}`}>
        <Nav
          label={en.nav.label}
          current={entry.rail ?? entry.id}
          items={screens.filter((s) => s.placement === 'top').map(item)}
          end={screens.filter((s) => s.placement === 'end').map(item)}
        >
          <button type="button" className="rail-action" aria-expanded={askOpen} onClick={() => { setAskOpen(!askOpen); }}>{icons.ask}{en.ask}</button>

        </Nav>
        <div className="workspace"><TopBar theme={theme} viewer={viewer.kind === 'ready' ? viewer.data : null} onTheme={() => { setTheme(theme === 'light' ? 'dark' : 'light'); }} >          <button
            type="button"
            className="linkish"
            onClick={onLogout}
          >
            {en.login.logout}
          </button></TopBar><main id="view">
          <Faults />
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
        </main></div>
        {!askOpen ? null : <AskPanel screen={en.nav[entry.id]} onClose={() => { setAskOpen(false); }} />}
      </div>

  );
}
