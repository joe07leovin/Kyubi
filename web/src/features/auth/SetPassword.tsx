import { useEffect, useState } from 'react';
import { Unreachable, type Fetch } from '../../api/client';
import type { Signed } from '../../api/firstRun';
import { PeopleRefused, passwordChars, redeemCode } from '../../api/people';
import { Brand } from '../../components/Brand';
import { Button } from '../../components/Button';
import { TextField } from '../../components/TextField';
import { en } from '../../strings/en';

const t = en.setPassword;
const characters = (text: string) => Array.from(text).length;
/** The page's own address, without the code. */
export const SET_PASSWORD_ROUTE = '#/set-password';
const PREFIX = `${SET_PASSWORD_ROUTE}/`;

/** The code a link carries in its fragment, if any. */
export function codeInHash(hash: string): string {
  if (!hash.startsWith(PREFIX)) { return ''; }
  try {
    return decodeURIComponent(hash.slice(PREFIX.length));
  } catch {
    return '';
  }
}

/** The words that end a link for good: ask for a new one. */
const FINAL = new Set(['code_expired', 'code_used', 'code_ended']);

type State =
  | { readonly kind: 'ready' }
  | { readonly kind: 'working' }
  | { readonly kind: 'done' }
  | { readonly kind: 'refused'; readonly word: string };

/**
 * Set a password from a reset link or a typed code: one password field with Show, one button.
 * The code is in the link's fragment, which is taken out of the address and the history as the
 * page opens; with no code in the address, the person types it.
 */
export function SetPassword({ fetcher, onSigned }: { readonly fetcher?: Fetch | undefined; readonly onSigned: (signed: Signed) => void }) {
  const [linked] = useState(() => codeInHash(window.location.hash));
  const [typed, setTyped] = useState('');
  const [password, setPassword] = useState('');
  const [shown, setShown] = useState(false);
  const [state, setState] = useState<State>({ kind: 'ready' });
  // The shortest password, as the box's people settings say (null until told: the box checks).
  const [least, setLeast] = useState<number | null>(null);
  useEffect(() => {
    let live = true;
    void passwordChars(fetcher).then((n) => { if (live) { setLeast(n); } });
    return () => { live = false; };
  }, [fetcher]);
  useEffect(() => {
    // The code leaves the address bar and the history at once, however the page was opened.
    if (window.location.hash !== SET_PASSWORD_ROUTE) {
      window.history.replaceState(null, '', `${window.location.pathname}${window.location.search}${SET_PASSWORD_ROUTE}`);
    }
  }, []);
  const code = linked === '' ? typed.trim() : linked;
  const tooShort = least !== null && characters(password) < least;
  const short = password.length > 0 && tooShort;
  const missing = [...(code === '' ? [t.needs.code] : []), ...(least !== null && tooShort ? [t.needs.password(least)] : []), ...(least === null && password === '' ? [t.needs.anyPassword] : [])];
  const help = least === null ? null : t.passwordHelp(least);
  const submit = (event: { preventDefault: () => void }) => {
    event.preventDefault();
    setState({ kind: 'working' });
    redeemCode(code, password, fetcher)
      .then((signed) => {
        setState({ kind: 'done' });
        setPassword('');
        onSigned(signed);
      })
      .catch((error: unknown) => {
        setState({ kind: 'refused', word: error instanceof PeopleRefused ? error.word : error instanceof Unreachable ? 'unreachable' : 'unavailable' });
      });
  };
  const word = state.kind === 'refused' ? state.word : null;
  const closed = word !== null && (FINAL.has(word) || (word === 'code_not_right' && linked !== ''));
  return (
    <main className="login first-run">
      <p className="brand-head"><Brand named hero /></p>
      <section className="panel" aria-labelledby="set-password-title">
        <div className="panel-head">
          <h1 id="set-password-title" className="h3">{t.title}</h1>
        </div>
        <div className="panel-body">
          {state.kind === 'done' ? <p className="help" role="status">{t.done}</p> : (
            <>
              <p className="help">{linked === '' ? t.explainTyped : t.explain}</p>
              {word === null ? null : <p className="field-problem" role="alert">{t.refused(word)}</p>}
              {closed ? <p className="help">{t.askAgain}</p> : (
                <form onSubmit={submit}>
                  {linked === '' ? <TextField id="set-password-code" label={t.code} value={typed} onChange={setTyped} placeholder={t.codeFormat} autoComplete="one-time-code" technical required /> : null}
                  <TextField id="set-password-new" label={t.password} type={shown ? 'text' : 'password'} value={password} onChange={setPassword} autoComplete="new-password" error={short ? help : null} required />
                  {short || help === null ? null : <p className="help">{help}</p>}
                  <button type="button" className="linkish" aria-pressed={shown} onClick={() => { setShown(!shown); }}>{shown ? t.hide : t.show}</button>
                  <div className="step-foot">
                    {missing.length === 0 ? <span /> : <p id="set-password-why" className="help step-why">{t.why(missing)}</p>}
                    <Button type="submit" className="btn" data-primary aria-describedby={missing.length === 0 ? undefined : 'set-password-why'} disabled={missing.length > 0} busy={state.kind === 'working'}>{t.submit}</Button>
                  </div>
                </form>
              )}
              {word !== null && !closed ? <p className="help">{t.askAgain}</p> : null}
            </>
          )}
        </div>
      </section>
    </main>
  );
}
