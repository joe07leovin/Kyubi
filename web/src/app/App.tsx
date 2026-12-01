import { PageTabsHost } from '../components/TabPanel';
import { Brand } from '../components/Brand';
import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';
import { Client, Refused, type Fetch } from '../api/client';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { AskPanel, ASK_SETUP_HREF } from '../components/AskPanel';
import { DropAnywhere, Upload } from '../components/Upload';
import { useEngine } from './engine';
import { AskRule } from '../features/rules/AskRule';
import { AskData } from '../features/ask-data/AskData';
import { RightPanel } from '../components/RightPanel';
import { NotificationsPanel } from '../components/NotificationsPanel';
import { TopBar, type Crumb } from '../components/TopBar';
import { FaultToast } from '../components/FaultToast';
import { FaultBanner } from '../components/FaultBanner';
import { useFaultToast } from './faultToast';
import { useAttention } from './Faults';
import { RecoveryBanner } from './KeyNotices';
import type { Fault } from '../lib/notifications';
import { PreferencesContext, usePreferences } from '../components/Preferences';
import { useViewerPreferences } from './preferences';
import { useLocationHash } from './url';
import { Nav, type NavItem } from '../components/Nav';
import { Login, type Session } from '../features/auth/Login';
import { FirstRun } from '../features/auth/FirstRun';
import { SET_PASSWORD_ROUTE, SetPassword } from '../features/auth/SetPassword';
import { forgetFirstRun, firstRunState, type FirstRunState } from '../api/firstRun';
import { en } from '../strings/en';
import { EngineContext, useAskAgain, useFirstAnswersPending, usePoll, type Engine } from './engine';
import { useSite } from './site';
import { useDecisionCount, useWaitingTagCount } from './decisions';
import { useLeaving } from './motion';
import { icon, screenFor, screens } from './registry';
import { after, within } from '../lib/timers';
import bootstrap from '../api/bootstrap.json';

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
  const [handoff, setHandoff] = useState(() => {
    const token = remembered();
    return token === null ? null : { token, failed: false };
  });
  const [cache] = useState(() => new QueryClient());
  const preferences = useViewerPreferences();
  const hash = useLocationHash();
  // A new box shows the first-run wizard; a box set up by it signs in with name and password.
  const [firstRun, setFirstRun] = useState<FirstRunState | 'checking'>('checking');
  // Bumped to ask the box again (it refused this tab's session: it may have been reset).
  const [asking, setAsking] = useState(0);
  const askAgain = useCallback(() => {
    forgetFirstRun();
    // Asked in the background: what shows stays until the box answers (a wrong password's
    // message is not lost), and a box in its wizard again then shows it.
    setAsking((n) => n + 1);
  }, []);

  useEffect(() => {
    let live = true;
    let cancel: () => void = () => undefined;
    // While the service starts (no answer, or "unavailable"), ask again: a box in first run never
    // falls back to the token login.
    const ask = () => {
      firstRunState(fetcher)
        .then((state) => {
          if (!live) { return; }
          setFirstRun(state);
          if (state === 'starting') { cancel = after(bootstrap.retry_ms, ask); }
        })
        .catch(() => { if (live) { setFirstRun('starting'); cancel = after(bootstrap.retry_ms, ask); } });
    };
    ask();
    return () => { live = false; cancel(); };
  }, [fetcher, asking]);


  useEffect(() => {
    if (handoff === null || handoff.failed) { return; }
    let live = true;
    const client = new Client(handoff.token, fetcher);
    void within(bootstrap.request_ms, (signal) => client.screens(signal))
      .then((settings) => {
        if (!live) { return; }
        setSession({ client, settings });
        setHandoff(null);
      })
      .catch((error: unknown) => {
        if (!live) { return; }
        if (error instanceof Refused && error.code === 'unauthorized') {
          remember(null);
          askAgain();
          setHandoff(null);
        } else {
          setHandoff({ ...handoff, failed: true });
        }
      });
    return () => { live = false; };
  }, [fetcher, handoff, askAgain]);

  const authenticate = (token: string) => {
    remember(token);
    setHandoff({ token, failed: false });
  };

  const engine = useMemo<Engine | null>(
    () => {
      // Once per session: a new session starts with nothing refused.
      let refusedOnce = false;
      return session === null
        ? null
        : {
            client: session.client,
            settings: session.settings,
            now,
            answered: () => undefined,
            lost: () => undefined,
            // A refused session asks the box once (not on every refused poll after it).
            refused: () => {
              if (refusedOnce) { return; }
              refusedOnce = true;
              askAgain();
            },
            logout: () => { remember(null); cache.clear(); setSession(null); },
          };
    },
    [session, now, cache, askAgain],
  );

  // A reset link or code, opened by the person: before any sign-in, whatever else the box shows.
  if (hash.startsWith(SET_PASSWORD_ROUTE)) {
    return (
      <SetPassword
        fetcher={fetcher}
        onSigned={(signed) => {
          window.history.replaceState(null, '', '#/');
          window.dispatchEvent(new HashChangeEvent('hashchange'));
          authenticate(signed.token);
        }}
      />
    );
  }
  if (engine === null && (handoff !== null || firstRun === 'starting' || firstRun === 'checking')) {
    const failed = handoff?.failed === true;
    return (
      <main className="login first-run">
        <p className="brand-head"><Brand named /></p>
        <section className="panel" aria-labelledby="starting-title">
          <div className="panel-head"><h1 id="starting-title" className="h3">{handoff === null ? en.firstRun.starting : en.login.opening}</h1></div>
          <div className="panel-body">
            <p className="help" role="status">{handoff === null ? en.firstRun.startingExplain : failed ? en.login.openFailed : en.login.opening}</p>
            {handoff !== null && failed ? <button type="button" className="btn" onClick={() => { setHandoff({ ...handoff, failed: false }); }}>{en.login.retryOpen}</button> : null}
          </div>
        </section>
      </main>
    );
  }
  if (engine === null && (firstRun === 'admin' || firstRun === 'recovery')) {
    return (
      <FirstRun
        start={firstRun}
        fetcher={fetcher}
        onDone={(signed, start) => {
          setFirstRun('finished');
          if (start === 'ask-setup') {
            window.location.hash = ASK_SETUP_HREF;
          } else if (start !== 'later') {
            window.location.hash = '#/setup';
          }
          if (start === 'ask') { preferences.setAskOpen(true); }
          authenticate(signed.token);
        }}
      />
    );
  }
  if (engine === null) {
    return (
      <Login
        passwords={firstRun === 'finished'}
        fetcher={fetcher}
        onAuthenticated={authenticate}
        onRefused={askAgain}
        onLogin={(next, token) => {
          remember(token);
          setSession(next);
        }}
      />
    );
  }
  return <QueryClientProvider client={cache}><EngineContext.Provider value={engine}><PreferencesContext.Provider value={preferences}><Workspace /></PreferencesContext.Provider></EngineContext.Provider></QueryClientProvider>;
}
function Workspace() {
  const [tabsHost, setTabsHost] = useState<HTMLDivElement | null>(null);
  const preferences = usePreferences();
  const { askOpen, setAskOpen } = preferences;
  const { client, settings } = useEngine();
  const [noticesOpen, setNoticesOpen] = useState(false);
  const hash = useLocationHash();
  const [site] = useSite();
  const entry = screenFor(hash);
  const [askMode, setAskMode] = useState(() => entry.id === 'rules' ? 'rule' : 'data');
  const active = noticesOpen ? 'notifications' : askOpen ? 'ask' : null;
  const leaving = useLeaving(active !== null, '--panel-motion');
  const closePanel = () => {
    setNoticesOpen(false);
    setAskOpen(false);
    document.getElementById(active === 'notifications' ? 'notifications-toggle' : 'ask-toggle')?.focus();
  };
  useEffect(() => {
    const keydown = (event: KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        if (!askOpen) { setAskMode(entry.id === 'rules' ? 'rule' : 'data'); }
        setNoticesOpen(false);
        setAskOpen(true);
        [...document.querySelectorAll<HTMLTextAreaElement>('.ask-panel [data-ask] textarea')]
          .find((input) => input.closest('[hidden], [inert]') === null)?.focus();
      }
      if (event.key === 'Escape' && active !== null && !event.defaultPrevented) {
        setNoticesOpen(false);
        setAskOpen(false);
        document.getElementById(active === 'notifications' ? 'notifications-toggle' : 'ask-toggle')?.focus();
      }
    };
    window.addEventListener('keydown', keydown);
    return () => { window.removeEventListener('keydown', keydown); };
  }, [active, askOpen, entry.id, setAskOpen]);
  const waiting = useDecisionCount();
  const waitingTags = useWaitingTagCount();
  const attention = useAttention();
  const waitingFirst = useFirstAnswersPending();
  const askAgain = useAskAgain();
  const faults =attention.state.kind === 'faults' ? attention.state.faults : [];
  const toast = useFaultToast(faults, attention.ready, active !== null || leaving, settings.notice_ms);
  const [priorFaults, setPriorFaults] = useState<readonly Fault[]>([]);
  const [earlier, setEarlier] = useState<readonly Fault[]>([]);
  if (attention.ready && attention.state.kind !== 'offline' && (
    priorFaults.length !== faults.length || priorFaults.some((prior) => !faults.some((fault) => fault.id === prior.id))
  )) {
    const resolved = priorFaults.filter((prior) => !faults.some((fault) => fault.id === prior.id));
    setPriorFaults(faults);
    if (resolved.length > 0) { setEarlier([...resolved, ...earlier.filter((prior) => !resolved.some((fault) => prior.id === fault.id))].slice(0, settings.page_items)); }
  }
  const item = (s: (typeof screens)[number]): NavItem => ({ id: s.id, label: en.nav[s.id], href: s.route, icon: icon(s), state: s.Screen === null ? 'later' : 'ready', soon: en.site.soon, countDescription: s.id === 'decisions' && waiting !== undefined ? en.shell.decisions(waiting) : undefined, fault: s.id === 'site' && faults.length > 0 ? en.shell.siteFault(faults.length) : undefined });
  const Screen = entry.Screen;
  // No crumb for a site not named yet (set-up names it when signed): never "Site not named".
  const siteLabel = site.kind === 'ready' ? (site.data.overview.site?.label ?? null) : null;
  const crumb: Crumb[] = entry.id === 'home' ? [{ label: en.r2.allSites }] : [
    ...(siteLabel === null || entry.id === 'site' ? [] : [{ label: siteLabel, href: '#/site' }]),
    { label: entry.id === 'site' ? (siteLabel ?? en.nav.site) : en.nav[entry.id] },
  ];
  const connection = attention.connection;
  return (
    <div className={`shell shell-ask-${active !== null ? 'open' : 'closed'}`}>
      <TopBar tabsRef={setTabsHost} connection={connection} crumb={crumb} box={site.kind === 'ready' ? site.data.overview.collector : null} askOpen={active === 'ask'} onAsk={() => {
        if (!askOpen) { setAskMode(entry.id === 'rules' ? 'rule' : 'data'); }
        setNoticesOpen(false);
        setAskOpen(active !== 'ask');
      }}
        noticesOpen={noticesOpen} onNotices={() => { setNoticesOpen(!noticesOpen); }}
        faultCount={attention.state.kind === 'offline' ? 1 : faults.length}
        warningCount={attention.state.kind === 'faults' ? attention.state.warnings?.length ?? 0 : Number(attention.state.kind === 'stale')}
        toast={toast.fault === null ? null : <FaultToast fault={toast.fault} onDismiss={toast.dismiss} />} />
      <Nav
        label={en.nav.label}
        current={entry.rail ?? entry.id}
        items={screens.filter((s) => s.placement === 'top').map(item)}
        end={screens.filter((s) => s.placement === 'end').map(item)}
      />
      <main id="view" aria-busy={waitingFirst ? true : undefined}>
        {/* Kyubi not answering, or every value old, bands every screen (design skill, banners). */}
        {attention.state.kind === 'offline' || attention.state.kind === 'stale' ? <FaultBanner state={attention.state} now={attention.now} onRetry={askAgain} /> : null}
        <RecoveryBanner />
        <DropAnywhere client={client}>
        <PageTabsHost.Provider value={tabsHost}>{Screen === null ? null : <Screen key={entry.route} />}</PageTabsHost.Provider>
        </DropAnywhere>
      </main>
      <RightPanel active={active} leaving={leaving} screen={en.nav[entry.id]} onClose={closePanel}
        ask={<AskPanelOf upload={<Upload client={client} />}>
          <div hidden={askMode === 'rule'}><AskData attach={<Upload client={client} label={en.notifications.attach} />} /></div>
          <div hidden={askMode !== 'rule'}><AskRule /></div>
        </AskPanelOf>}
        notices={<NotificationsPanel state={attention.state} now={attention.now} waiting={waiting} waitingTags={waitingTags} earlier={earlier} />} />
    </div>
  );
}

/** The Ask panel with Ask's setup read through the one engine cache. */
function AskPanelOf({ children, upload }: { readonly children?: ReactNode; readonly upload?: ReactNode }) {
  const [setup] = usePoll((client, signal) => client.askSetup(signal), 'ask-setup');
  return <AskPanel upload={upload} setup={setup.kind === 'ready' ? setup.data : null}>{children}</AskPanel>;
}
