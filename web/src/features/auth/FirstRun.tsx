import { useEffect, useState, type ReactNode } from 'react';
import { Button } from '../../components/Button';
import { Client, Unreachable, type Fetch } from '../../api/client';
import { createAdmin, firstRunRules, finishFirstRun, FirstRunRefused, readRecoveryKey, signIn, type Signed } from '../../api/firstRun';
import type { DraftConnection } from '../../api/types';
import { Brand } from '../../components/Brand';
import { ChoiceCards } from '../../components/ChoiceCards';
import { TextField } from '../../components/TextField';
import { formText, useFilled, type Submitted } from '../../components/useFilled';
import { en } from '../../strings/en';

const t = en.firstRun;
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

type Stage = { readonly kind: 'admin' } | { readonly kind: 'sign-in' } | { readonly kind: 'recovery'; readonly signed: Signed } | { readonly kind: 'site'; readonly signed: Signed };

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
      return <RecoveryStep signed={stage.signed} recoveryKey={recovery} onKey={setRecovery} onStored={() => { setStage({ kind: 'site', signed: stage.signed }); }} fetcher={fetcher} />;
    case 'site':
      return <SiteStep signed={stage.signed} fetcher={fetcher} onChoose={(chosen) => { onDone(stage.signed, chosen); }} />;
  }
}

function Page({ step, title, explain, children, wide = false }: { readonly step: number | null; readonly title: string; readonly explain: string; readonly children: ReactNode; readonly wide?: boolean }) {
  return (
    <main className={wide ? 'login first-run first-run-wide' : 'login first-run'}>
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

/** The printed code is two groups. */
const HALVES = 2;

/** The one-time code as printed: its digits, a dash after the first half (`1234-5678`). Without
 * the digit count (an older engine) the text stays as typed. */
export function asCode(typed: string, digits: number | null): string {
  if (digits === null) {
    return typed;
  }
  const only = typed.replace(/\D/gu, '').slice(0, digits);
  const half = Math.ceil(digits / HALVES);
  return only.length > half ? `${only.slice(0, half)}-${only.slice(half)}` : only;
}

function AdminStep({ fetcher, onSigned }: { readonly fetcher?: Fetch | undefined; readonly onSigned: (signed: Signed) => void }) {
  const [code, setCode] = useState('');
  // The first run's settings: the code's digits (the field formats as typed) and the shortest
  // password. Null until told: the box checks.
  const [digits, setDigits] = useState<number | null>(null);
  const [least, setLeast] = useState<number | null>(null);
  useEffect(() => {
    let live = true;
    void firstRunRules(fetcher).then((rules) => {
      if (live) {
        setDigits(rules.codeDigits);
        setLeast(rules.passwordChars);
      }
    });
    return () => { live = false; };
  }, [fetcher]);
  const [name, setName] = useState('');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const tooShort = least !== null && characters(password) < least;
  const short = password.length > 0 && tooShort;
  const help = least === null ? null : t.admin.passwordHelp(least);
  const missing = [
    ...(code.trim() === '' ? [t.why.code] : []),
    ...(name.trim() === '' ? [t.why.name] : []),
    ...(least !== null && tooShort ? [t.why.password(least)] : []),
    ...(least === null && password === '' ? [t.why.yourPassword] : []),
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
        <TextField id="first-run-code" label={t.admin.code} type="text" inputMode="numeric" placeholder={t.admin.codeFormat} value={code} onChange={(v) => { setCode(asCode(v, digits)); }} autoComplete="one-time-code" required />
        <p className="help">{t.admin.codeHelp}</p>
        <TextField id="first-run-name" label={t.admin.name} value={name} onChange={setName} autoComplete="username" required />
        <TextField id="first-run-password" label={t.admin.password} type="password" value={password} onChange={setPassword} autoComplete="new-password" error={short ? help : null} required />
        {short || help === null ? null : <p className="help">{help}</p>}
        {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
        <div className="step-foot">
          <Why id="admin-why" missing={missing} />
          <Button type="submit" className="btn" data-primary aria-describedby={missing.length === 0 ? undefined : 'admin-why'} disabled={missing.length > 0} busy={busy}>{t.next}</Button>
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

const SIGN_IN_FIELDS = ['name', 'password'] as const;

/** Name and password, the admin's sign-in; also the sign-in page once set-up is over. */
export function PasswordForm({ fetcher, onSigned, onRefused }: { readonly fetcher?: Fetch | undefined; readonly onSigned: (signed: Signed) => void; readonly onRefused?: (() => void) | undefined }) {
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
      .catch((error: unknown) => {
        setProblem(said(error));
        setBusy(false);
        // Refused: the box may have been reset; whoever shows this form asks it again.
        if (error instanceof FirstRunRefused) { onRefused?.(); }
      });
  };
  return (
    <form ref={form} onSubmit={submit}>
      <TextField id="sign-in-name" name="name" label={en.password.name} autoComplete="username" required />
      <TextField id="sign-in-password" name="password" label={en.password.password} type="password" autoComplete="current-password" required />
      {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
      <div className="step-foot">
        <Why id="sign-in-why" missing={missing} />
        <Button type="submit" className="btn" data-primary aria-describedby={missing.length === 0 ? undefined : 'sign-in-why'} disabled={missing.length > 0} busy={busy}>{en.password.submit}</Button>
      </div>
    </form>
  );
}

/** A key as shown on its one line: as given when it carries its own dashes, else in fixed
 * groups of four. The copy and the saved sheet carry the key exactly as given. */
export function shownKey(key: string): string {
  return key.includes('-') ? key : (key.match(/.{1,4}/gu) ?? [key]).join(' ');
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
  const [problem, setProblem] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  // Read when the step opens: the engine hands out the same key until set-up ends, so a remount
  // or a reload shows the key already given, never a new one.
  useEffect(() => {
    if (key !== null) {
      return;
    }
    let live = true;
    readRecoveryKey(signed.token, fetcher)
      .then((k) => { if (live) { onKey(k); } })
      .catch((error: unknown) => { if (live) { setProblem(said(error)); } });
    return () => { live = false; };
  }, [key, signed.token, fetcher, onKey]);
  const copy = () => {
    if (key === null) { return; }
    void navigator.clipboard.writeText(key).then(() => { setCopied(true); }, () => { setCopied(false); });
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
  // The key is stored: the first run ends here (the installer installed the adapters).
  const [ending, setEnding] = useState(false);
  const finish = (event: { preventDefault: () => void }) => {
    event.preventDefault();
    setEnding(true);
    setProblem(null);
    finishFirstRun(signed.token, fetcher)
      .then(onStored)
      .catch((error: unknown) => { setProblem(said(error)); setEnding(false); });
  };
  return (
    <Page step={2} title={t.recovery.title} explain={t.recovery.explain}>
      <form onSubmit={finish}>
        <p className="caption" id="recovery-key-label">{t.recovery.key}</p>
        {key === null
          ? <p className="help" role="status">{t.recovery.loading}</p>
          : <p className="recovery-key mono" aria-labelledby="recovery-key-label">{shownKey(key)}</p>}
        <div className="acts">
          <button type="button" className="btn-2" disabled={key === null} onClick={copy}>{copied ? t.recovery.copied : t.recovery.copy}</button>
          <button type="button" className="btn-2" disabled={key === null} onClick={save}>{t.recovery.save}</button>
        </div>
        <label className="stored-check">
          <input type="checkbox" checked={stored} disabled={key === null} onChange={(e) => { setStored(e.target.checked); }} />
          {t.recovery.stored}
        </label>
        {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
        <div className="step-foot">
          <Why id="recovery-why" missing={missing} />
          <Button type="submit" className="btn" data-primary aria-describedby={missing.length === 0 ? undefined : 'recovery-why'} disabled={missing.length > 0} busy={ending}>{t.next}</Button>
        </div>
      </form>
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
    <Page step={3} title={t.site.title} explain={t.site.explain}>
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
