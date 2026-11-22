import { useEffect, useState, type ReactNode } from 'react';
import { Client, Unreachable, type Fetch } from '../../api/client';
import { createAdmin, finishFirstRun, FirstRunRefused, installPlugins, plugins, recoveryKey, signIn, type PluginCard, type PluginResult, type Signed } from '../../api/firstRun';
import type { DraftConnection } from '../../api/types';
import { AdapterCards } from '../../components/AdapterCards';
import { Brand } from '../../components/Brand';
import { ChoiceCards } from '../../components/ChoiceCards';
import { TextField } from '../../components/TextField';
import { formText, useFilled, type Submitted } from '../../components/useFilled';
import { en } from '../../strings/en';

const t = en.firstRun;
/** The shortest password the box accepts, in characters. */
const PASSWORD_CHARS = 12;
const characters = (text: string) => Array.from(text).length;

function said(error: unknown): string {
  if (error instanceof FirstRunRefused) {
    return t.refused(error.word);
  }
  return error instanceof Unreachable ? en.unreachable.title : t.refused('unavailable');
}

/** Where set-up goes after step 3: the set-up form, the form with Ask open, Settings › Ask, or nowhere yet. */
export type Start = 'template' | 'setup' | 'ask' | 'ask-setup' | 'later';

/** The reason a way on is closed, said beside it rather than only fading the button. */
function Why({ id, missing }: { readonly id: string; readonly missing: readonly string[] }) {
  return missing.length === 0 ? <span /> : <p id={id} className="help step-why">{t.why.needs(missing)}</p>;
}

type Stage = { readonly kind: 'admin' } | { readonly kind: 'sign-in' } | { readonly kind: 'recovery'; readonly signed: Signed } | { readonly kind: 'connect'; readonly signed: Signed } | { readonly kind: 'site'; readonly signed: Signed };

/**
 * The browser set-up of a new box, the same on every system: (1) the first admin, with the
 * installer's one-time code; (2) the recovery key, shown once, stored before going on; (3) what
 * to connect: the packages that came with Kyubi, only the ticked ones installed, then the end of
 * the first run; (4) the hand-over to the set-up form. `start` is where the box is (a browser that closed after step 1
 * signs in and goes on at step 2).
 */
export function FirstRun({ start, fetcher, onDone }: {
  readonly start: 'admin' | 'recovery';
  readonly fetcher?: Fetch | undefined;
  /** Set-up is over: the session, and where to go from step 3. */
  readonly onDone: (signed: Signed, start: Start) => void;
}) {
  const [stage, setStage] = useState<Stage>(start === 'admin' ? { kind: 'admin' } : { kind: 'sign-in' });
  // The recovery key shown, held by the first run itself: a remount of its step keeps it.
  const [recovery, setRecovery] = useState<string | null>(null);
  switch (stage.kind) {
    case 'admin':
      return <AdminStep fetcher={fetcher} onSigned={(signed) => { setStage({ kind: 'recovery', signed }); }} />;
    case 'sign-in':
      return <SignInStep fetcher={fetcher} onSigned={(signed) => { setStage({ kind: 'recovery', signed }); }} />;
    case 'recovery':
      return <RecoveryStep signed={stage.signed} recoveryKey={recovery} onKey={setRecovery} onStored={() => { setStage({ kind: 'connect', signed: stage.signed }); }} fetcher={fetcher} />;
    case 'connect':
      return <ConnectStep signed={stage.signed} fetcher={fetcher} onDone={() => { setStage({ kind: 'site', signed: stage.signed }); }} />;
    case 'site':
      return <SiteStep signed={stage.signed} fetcher={fetcher} onChoose={(chosen) => { onDone(stage.signed, chosen); }} />;
  }
}

function Page({ step, title, explain, children }: { readonly step: number | null; readonly title: string; readonly explain: string; readonly children: ReactNode }) {
  return (
    <main className="login first-run">
      <p className="brand-head"><Brand named hero /></p>
      <section className="panel" aria-labelledby="first-run-title">
        <div className="panel-head">
          {step === null ? null : <p className="caption">{t.of(step)}</p>}
          <h1 id="first-run-title" className="h3">{title}</h1>
        </div>
        <div className="panel-body">
          <p className="help">{explain}</p>
          {children}
        </div>
      </section>
    </main>
  );
}

function AdminStep({ fetcher, onSigned }: { readonly fetcher?: Fetch | undefined; readonly onSigned: (signed: Signed) => void }) {
  const [code, setCode] = useState('');
  const [name, setName] = useState('');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const short = password.length > 0 && characters(password) < PASSWORD_CHARS;
  const missing = [
    ...(code.trim() === '' ? [t.why.code] : []),
    ...(name.trim() === '' ? [t.why.name] : []),
    ...(characters(password) < PASSWORD_CHARS ? [t.why.password] : []),
  ];
  const submit = (event: { preventDefault: () => void }) => {
    event.preventDefault();
    setBusy(true);
    setProblem(null);
    createAdmin(code.trim(), name.trim(), password, fetcher)
      .then(onSigned)
      .catch((error: unknown) => { setProblem(said(error)); setBusy(false); });
  };
  return (
    <Page step={1} title={t.admin.title} explain={t.admin.explain}>
      <form onSubmit={submit}>
        <TextField id="first-run-code" label={t.admin.code} type="text" placeholder={t.admin.codeFormat} value={code} onChange={setCode} autoComplete="one-time-code" required />
        <p className="help">{t.admin.codeHelp}</p>
        <TextField id="first-run-name" label={t.admin.name} value={name} onChange={setName} autoComplete="username" required />
        <TextField id="first-run-password" label={t.admin.password} type="password" value={password} onChange={setPassword} autoComplete="new-password" error={short ? t.admin.passwordHelp : null} required />
        {short ? null : <p className="help">{t.admin.passwordHelp}</p>}
        {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
        <div className="step-foot">
          <Why id="admin-why" missing={missing} />
          <button type="submit" className="btn" data-primary aria-describedby={missing.length === 0 ? undefined : 'admin-why'} disabled={busy || missing.length > 0}>{busy ? t.checking : t.next}</button>
        </div>
      </form>
    </Page>
  );
}

function SignInStep({ fetcher, onSigned }: { readonly fetcher?: Fetch | undefined; readonly onSigned: (signed: Signed) => void }) {
  return (
    <Page step={2} title={t.signIn.title} explain={t.signIn.explain}>
      <PasswordForm fetcher={fetcher} onSigned={onSigned} />
    </Page>
  );
}

/** The sign-in form's fields, by name. */
const SIGN_IN_FIELDS = ['name', 'password'] as const;

/** Name and password, the admin's sign-in; also the sign-in page once set-up is over. */
export function PasswordForm({ fetcher, onSigned }: { readonly fetcher?: Fetch | undefined; readonly onSigned: (signed: Signed) => void }) {
  // Filled as the page shows it, autofill included: never from React state alone.
  const { ref: form, filled } = useFilled(SIGN_IN_FIELDS);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const missing = [...(filled.has('name') ? [] : [t.why.name]), ...(filled.has('password') ? [] : [t.why.yourPassword])];
  const submit = (event: Submitted) => {
    event.preventDefault();
    const name = formText(event.currentTarget, 'name').trim();
    const password = formText(event.currentTarget, 'password');
    setBusy(true);
    setProblem(null);
    signIn(name, password, fetcher)
      .then(onSigned)
      .catch((error: unknown) => { setProblem(said(error)); setBusy(false); });
  };
  return (
    <form ref={form} onSubmit={submit}>
      <TextField id="sign-in-name" name="name" label={en.password.name} autoComplete="username" required />
      <TextField id="sign-in-password" name="password" label={en.password.password} type="password" autoComplete="current-password" required />
      {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
      <div className="step-foot">
        <Why id="sign-in-why" missing={missing} />
        <button type="submit" className="btn" data-primary aria-describedby={missing.length === 0 ? undefined : 'sign-in-why'} disabled={busy || missing.length > 0}>{busy ? t.checking : en.password.submit}</button>
      </div>
    </form>
  );
}

function RecoveryStep({ signed, recoveryKey: key, onKey, fetcher, onStored }: {
  readonly signed: Signed;
  /** The key already shown in this first run, if any. */
  readonly recoveryKey: string | null;
  readonly onKey: (key: string) => void;
  readonly fetcher?: Fetch | undefined;
  readonly onStored: () => void;
}) {
  const [stored, setStored] = useState(false);
  const [making, setMaking] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  // Asked for on a click (no change is sent from an effect); the engine hands out the same key
  // until set-up ends, so a reloaded page shows the key already given.
  const make = () => {
    setMaking(true);
    setProblem(null);
    recoveryKey(signed.token, fetcher)
      .then(onKey)
      .catch((error: unknown) => { setProblem(said(error)); })
      .finally(() => { setMaking(false); });
  };
  const missing = key === null ? [t.why.key] : stored ? [] : [t.why.stored];
  const sheet = key === null ? '' : t.recovery.sheet(key, window.location.host);
  const save = () => {
    const link = document.createElement('a');
    link.href = URL.createObjectURL(new Blob([sheet], { type: 'text/plain' }));
    link.download = t.recovery.fileName;
    link.click();
    URL.revokeObjectURL(link.href);
  };
  // The first run ends after step 3 (what to connect), so a package can still be installed.
  const finish = (event: { preventDefault: () => void }) => {
    event.preventDefault();
    onStored();
  };
  return (
    <Page step={2} title={t.recovery.title} explain={t.recovery.explain}>
      <form onSubmit={finish}>
        <p className="caption" id="recovery-key-label">{t.recovery.key}</p>
        {key === null
          ? <p className="help"><button type="button" className="btn-2" disabled={making} onClick={make}>{making ? t.recovery.loading : t.recovery.make}</button> {t.recovery.once}</p>
          : <p className="recovery-key mono" aria-labelledby="recovery-key-label">{key}</p>}
        <div className="acts">
          <button type="button" className="btn-2" disabled={key === null} onClick={() => { window.print(); }}>{t.recovery.print}</button>
          <button type="button" className="btn-2" disabled={key === null} onClick={save}>{t.recovery.save}</button>
        </div>
        <label className="stored-check">
          <input type="checkbox" checked={stored} disabled={key === null} onChange={(e) => { setStored(e.target.checked); }} />
          {t.recovery.stored}
        </label>
        {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
        <div className="step-foot">
          <Why id="recovery-why" missing={missing} />
          <button type="submit" className="btn" data-primary aria-describedby={missing.length === 0 ? undefined : 'recovery-why'} disabled={missing.length > 0}>{t.next}</button>
        </div>
      </form>
    </Page>
  );
}

type Group = 'all' | PluginCard['group'];
const GROUPS: readonly Group[] = ['all', 'plant', 'business', 'out'];

/**
 * Step 3: what to connect. The packages that came with Kyubi as cards (picture, tags, one line,
 * all from each package's card file); searchable, shown by what they connect; some ticked for
 * this box's role. Only the ticked ones are installed, then the first run ends. A box that offers
 * none ends the first run and goes on.
 */
function ConnectStep({ signed, fetcher, onDone }: { readonly signed: Signed; readonly fetcher?: Fetch | undefined; readonly onDone: () => void }) {
  const [offered, setOffered] = useState<readonly PluginCard[] | null>(null);
  const [ticked, setTicked] = useState<ReadonlySet<string>>(new Set());
  const [query, setQuery] = useState('');
  const [group, setGroup] = useState<Group>('all');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [results, setResults] = useState<readonly PluginResult[] | null>(null);
  const finish = () => {
    setBusy(true);
    setProblem(null);
    finishFirstRun(signed.token, fetcher)
      .then(onDone)
      .catch((error: unknown) => { setProblem(said(error)); setBusy(false); });
  };
  const end = (install: readonly string[]) => {
    if (install.length === 0) {
      finish();
      return;
    }
    setBusy(true);
    setProblem(null);
    installPlugins(signed.token, install, fetcher, (job) => { setResults(job.results); })
      .then((done) => {
        // Every one installed: go on. Otherwise stay, each reason beside its connector.
        if (done.every((r) => r.result === 'installed' || r.result === 'already_installed')) {
          finish();
        } else {
          setProblem(t.connect.notAll);
          setBusy(false);
        }
      })
      .catch((error: unknown) => { setProblem(said(error)); setBusy(false); });
  };
  useEffect(() => {
    let live = true;
    plugins(signed.token, fetcher)
      .then((cards) => {
        if (!live) {
          return;
        }
        if (cards === null || cards.length === 0) {
          end([]);
          return;
        }
        setOffered(cards);
        setTicked(new Set(cards.filter((c) => c.ticked).map((c) => c.id)));
      })
      .catch((error: unknown) => { if (live) { setProblem(said(error)); } });
    return () => { live = false; };
    // Once per session: `end` is the same work each time.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [signed.token, fetcher]);
  const words = query.trim().toLowerCase();
  const shown = (offered ?? []).filter((c) => (group === 'all' || c.group === group)
    && (words === '' || [c.id, c.description, ...c.tags].some((w) => w.toLowerCase().includes(words))));
  const install = (offered ?? []).filter((c) => ticked.has(c.id) && !c.installed).map((c) => c.id);
  const flip = (id: string) => {
    const next = new Set(ticked);
    if (next.has(id)) {
      next.delete(id);
    } else {
      next.add(id);
    }
    setTicked(next);
  };
  return (
    <Page step={3} title={t.connect.title} explain={t.connect.explain}>
      {offered === null ? <p className="help">{problem === null ? t.connect.loading : null}</p> : <>
        <TextField id="connect-search" label={t.connect.search} value={query} onChange={setQuery} />
        <ChoiceCards
          label={t.connect.filter}
          name="connect-group"
          selected={group}
          onSelect={(id) => { setGroup(GROUPS.find((g) => g === id) ?? 'all'); }}
          choices={GROUPS.map((g) => ({ id: g, title: t.connect.groups[g], detail: null }))}
        />
        <p className="caption" role="status">{t.connect.ticked(ticked.size)}</p>
        {shown.length === 0 ? <p className="help">{t.connect.none}</p> : (
          <AdapterCards
            label={t.connect.list}
            cards={shown.map((c) => ({ id: c.id, title: c.id, version: c.installed ? `${c.version} · ${t.connect.installed}` : c.version, description: c.description, icon: c.icon, tags: c.tags }))}
            selected={null}
            chosen={ticked}
            onPick={flip}
          />
        )}
      </>}
      {results === null ? null : (
        <section aria-label={t.connect.results}>
          <h3 className="h3">{t.connect.results}</h3>
          <ul className="install-results" aria-live="polite">
            {results.map((r) => <li key={r.id}><span>{r.id}</span> <span className="caption">{t.connect.outcome[r.result]}{r.reason === null ? '' : `: ${r.reason}`}</span></li>)}
          </ul>
        </section>
      )}
      {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
      <div className="step-foot">
        <span />
        {results !== null && !busy && results.every((r) => r.result !== 'waiting')
          ? <button type="button" className="btn" data-primary onClick={finish}>{t.connect.goAnyway}</button>
          : <button type="button" className="btn" data-primary disabled={busy || offered === null} onClick={() => { end(install); }}>{busy ? t.checking : install.length === 0 ? t.connect.goNone : t.connect.go}</button>}
      </div>
    </Page>
  );
}

/**
 * Step 3: the starts the design offers. What was found is the set-up form's own list (the
 * engine's set-up draft: each source and the points its browse found), never a second copy;
 * a start Kyubi does not have yet is named, not choosable.
 */
function SiteStep({ signed, fetcher, onChoose }: { readonly signed: Signed; readonly fetcher?: Fetch | undefined; readonly onChoose: (start: Start) => void }) {
  const [found, setFound] = useState<readonly DraftConnection[] | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [chosen, setChosen] = useState<'template' | 'setup' | 'ask'>('setup');
  const [templates, setTemplates] = useState<readonly string[]>([]);
  useEffect(() => {
    let live = true;
    const client = new Client(signed.token, fetcher);
    client.setupDraft()
      .then((view) => { if (live) { setFound(view.draft.sources.filter((c) => c.found.length > 0)); } })
      .catch((error: unknown) => { if (live) { setProblem(said(error)); } });
    // The site templates this Kyubi offers (the set-up form's own list); none: the start is not shown.
    client.setupChoices()
      .then((offer) => { if (live) { setTemplates(offer.templates.map((x) => x.label)); } })
      .catch(() => undefined);
    return () => { live = false; };
  }, [signed.token, fetcher]);
  const foundDetail = problem !== null
    ? <span>{problem}</span>
    : found === null || found.length === 0
      ? <><span>{t.site.nothingFound}</span><small>{t.site.networkLater}</small></>
      : found.map((c) => <span key={c.id}>{t.site.foundSource(c.id, c.found.length)}</span>);
  return (
    <Page step={4} title={t.site.title} explain={t.site.explain}>
      <ChoiceCards
        label={t.site.starts}
        name="first-site-start"
        selected={chosen}
        onSelect={(id) => { setChosen(id === 'ask' ? 'ask' : id === 'template' ? 'template' : 'setup'); }}
        choices={[
          ...(templates.length === 0 ? [] : [{ id: 'template', title: t.site.template, detail: <span>{templates.join(' · ')}</span> }]),
          { id: 'setup', title: t.site.found, detail: foundDetail },
          { id: 'ask', title: t.site.ask, detail: <span>{t.site.askDetail}</span> },
        ]}
      />
      <p className="help">{t.site.askProvider} <button type="button" className="linkish" onClick={() => { onChoose('ask-setup'); }}>{t.site.askChoose}</button></p>
      <div className="step-foot">
        <button type="button" className="btn-2" onClick={() => { onChoose('later'); }}>{t.site.later}</button>
        <button type="button" className="btn" data-primary onClick={() => { onChoose(chosen); }}>{t.site.go}</button>
      </div>
    </Page>
  );
}
