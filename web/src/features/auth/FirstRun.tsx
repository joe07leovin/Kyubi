import { useEffect, useState, type ReactNode } from 'react';
import { Unreachable, type Fetch } from '../../api/client';
import { createAdmin, finishFirstRun, FirstRunRefused, recoveryKey, signIn, type Signed } from '../../api/firstRun';
import { TextField } from '../../components/TextField';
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

type Stage = { readonly kind: 'admin' } | { readonly kind: 'sign-in' } | { readonly kind: 'recovery'; readonly signed: Signed } | { readonly kind: 'site'; readonly signed: Signed };

/**
 * The browser set-up of a new box, the same on every system: (1) the first admin, with the
 * installer's one-time code; (2) the recovery key, shown once, stored before going on; (3) the
 * hand-over to the set-up form. `start` is where the box is (a browser that closed after step 1
 * signs in and goes on at step 2).
 */
export function FirstRun({ start, fetcher, onDone }: {
  readonly start: 'admin' | 'recovery';
  readonly fetcher?: Fetch | undefined;
  /** Set-up is over: the session, and whether to open the set-up form. */
  readonly onDone: (signed: Signed, setUpSite: boolean) => void;
}) {
  const [stage, setStage] = useState<Stage>(start === 'admin' ? { kind: 'admin' } : { kind: 'sign-in' });
  switch (stage.kind) {
    case 'admin':
      return <AdminStep fetcher={fetcher} onSigned={(signed) => { setStage({ kind: 'recovery', signed }); }} />;
    case 'sign-in':
      return <SignInStep fetcher={fetcher} onSigned={(signed) => { setStage({ kind: 'recovery', signed }); }} />;
    case 'recovery':
      return <RecoveryStep signed={stage.signed} fetcher={fetcher} onStored={() => { setStage({ kind: 'site', signed: stage.signed }); }} />;
    case 'site':
      return <SiteStep onChoose={(setUp) => { onDone(stage.signed, setUp); }} />;
  }
}

function Page({ step, title, explain, children }: { readonly step: number | null; readonly title: string; readonly explain: string; readonly children: ReactNode }) {
  return (
    <main className="login first-run">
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
        <TextField id="first-run-code" label={t.admin.code} value={code} onChange={setCode} autoComplete="one-time-code" required />
        <p className="help">{t.admin.codeHelp}</p>
        <TextField id="first-run-name" label={t.admin.name} value={name} onChange={setName} autoComplete="username" required />
        <TextField id="first-run-password" label={t.admin.password} type="password" value={password} onChange={setPassword} autoComplete="new-password" error={short ? t.admin.passwordHelp : null} required />
        {short ? null : <p className="help">{t.admin.passwordHelp}</p>}
        {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
        <div className="step-foot">
          <span />
          <button type="submit" className="btn" data-primary disabled={busy || code.trim() === '' || name.trim() === '' || characters(password) < PASSWORD_CHARS}>{busy ? t.checking : t.next}</button>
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

/** Name and password, the admin's sign-in; also the sign-in page once set-up is over. */
export function PasswordForm({ fetcher, onSigned }: { readonly fetcher?: Fetch | undefined; readonly onSigned: (signed: Signed) => void }) {
  const [name, setName] = useState('');
  const [password, setPassword] = useState('');
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const submit = (event: { preventDefault: () => void }) => {
    event.preventDefault();
    setBusy(true);
    setProblem(null);
    signIn(name.trim(), password, fetcher)
      .then(onSigned)
      .catch((error: unknown) => { setProblem(said(error)); setBusy(false); });
  };
  return (
    <form onSubmit={submit}>
      <TextField id="sign-in-name" label={en.password.name} value={name} onChange={setName} autoComplete="username" required />
      <TextField id="sign-in-password" label={en.password.password} type="password" value={password} onChange={setPassword} autoComplete="current-password" required />
      {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
      <div className="step-foot">
        <span />
        <button type="submit" className="btn" data-primary disabled={busy || name.trim() === '' || password === ''}>{busy ? t.checking : en.password.submit}</button>
      </div>
    </form>
  );
}

function RecoveryStep({ signed, fetcher, onStored }: { readonly signed: Signed; readonly fetcher?: Fetch | undefined; readonly onStored: () => void }) {
  const [key, setKey] = useState<string | null>(null);
  const [stored, setStored] = useState(false);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    recoveryKey(signed.token, fetcher)
      .then((made) => { if (live) { setKey(made); } })
      .catch((error: unknown) => { if (live) { setProblem(said(error)); } });
    return () => { live = false; };
  }, [signed.token, fetcher]);
  const sheet = key === null ? '' : t.recovery.sheet(key, window.location.host);
  const save = () => {
    const link = document.createElement('a');
    link.href = URL.createObjectURL(new Blob([sheet], { type: 'text/plain' }));
    link.download = t.recovery.fileName;
    link.click();
    URL.revokeObjectURL(link.href);
  };
  const finish = (event: { preventDefault: () => void }) => {
    event.preventDefault();
    setBusy(true);
    setProblem(null);
    finishFirstRun(signed.token, fetcher)
      .then(onStored)
      .catch((error: unknown) => { setProblem(said(error)); setBusy(false); });
  };
  return (
    <Page step={2} title={t.recovery.title} explain={t.recovery.explain}>
      <form onSubmit={finish}>
        <p className="caption" id="recovery-key-label">{t.recovery.key}</p>
        {key === null
          ? <p className="help">{problem === null ? t.recovery.loading : null}</p>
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
          <span />
          <button type="submit" className="btn" data-primary disabled={busy || key === null || !stored}>{busy ? t.checking : t.next}</button>
        </div>
      </form>
    </Page>
  );
}

function SiteStep({ onChoose }: { readonly onChoose: (setUp: boolean) => void }) {
  return (
    <Page step={3} title={t.site.title} explain={t.site.explain}>
      <div className="step-foot">
        <button type="button" className="btn-2" onClick={() => { onChoose(false); }}>{t.site.later}</button>
        <button type="button" className="btn" data-primary onClick={() => { onChoose(true); }}>{t.site.go}</button>
      </div>
    </Page>
  );
}

