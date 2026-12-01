// The first run of a box and password sign-in: the only calls made before a session exists.
// Same origin; the browser keeps the session token only in this tab.
import { Unreachable, type Fetch } from './client';
import { within } from '../lib/timers';
import bootstrap from './bootstrap.json';

/** Where the first run is: a step of the wizard, finished, or not offered on this box. */
/** Where the box is: in the wizard (admin, recovery), set up by it (finished), never set up by
 * it (none: this door serves no wizard), or not answering yet (starting: ask again). */
export type FirstRunState = 'admin' | 'recovery' | 'finished' | 'none' | 'starting';

/** What the front door said no to, as its fixed word (wrong_code, locked, bad_name, …). */
export class FirstRunRefused extends Error {
  constructor(readonly word: string) {
    super(word);
    this.name = 'FirstRunRefused';
  }
}

export interface Signed {
  readonly token: string;
  readonly name: string;
}

const OK = 200;
const GONE = 410;
const NOT_HERE = 404;
const NOT_KNOWN = 501;

const defaultFetch: Fetch = (input, init) => fetch(input, init);

async function send(fetcher: Fetch, method: 'GET' | 'POST', path: string, body: unknown, token: string | null, signal?: AbortSignal): Promise<{ readonly status: number; readonly value: unknown }> {
  const headers: Record<string, string> = { 'Content-Type': 'application/json' };
  if (token !== null) {
    headers.Authorization = `Bearer ${token}`;
  }
  let response: Response;
  try {
    response = await fetcher(path, { method, headers, body: method === 'GET' ? null : JSON.stringify(body), credentials: 'omit', cache: 'no-store', ...(signal === undefined ? {} : { signal }) });
  } catch {
    throw new Unreachable();
  }
  let value: unknown = null;
  try {
    value = await response.json();
  } catch {
    value = null;
  }
  return { status: response.status, value };
}

function field(value: unknown, key: string): string {
  if (typeof value === 'object' && value !== null) {
    const found: unknown = Reflect.get(value, key);
    if (typeof found === 'string') {
      return found;
    }
  }
  throw new FirstRunRefused('unavailable');
}

async function ok(fetcher: Fetch, path: string, body: unknown, token: string | null, method: 'GET' | 'POST' = 'POST'): Promise<unknown> {
  const answer = await send(fetcher, method, path, body, token);
  if (answer.status !== OK) {
    let word = 'unavailable';
    try {
      word = field(answer.value, 'error');
    } catch {
      // A refusal without a word is told as "not available".
    }
    throw new FirstRunRefused(word);
  }
  return answer.value;
}

// The box's confirmed answer that set-up is over (410), kept for this tab's session, so a page
// load asks the box once, not each time. Only that answer is kept: "no wizard here" (404, 501)
// may be a front door that is still starting or a proxy in between, so it is asked again.
export const SETTLED_KEY = 'kyubi.first-run.settled';

function settled(): FirstRunState | null {
  try {
    return window.sessionStorage.getItem(SETTLED_KEY) === 'finished' ? 'finished' : null;
  } catch {
    return null;
  }
}

function settle(): void {
  try {
    window.sessionStorage.setItem(SETTLED_KEY, 'finished');
  } catch {
    // A private or read-only browser still works; it asks again on the next page load.
  }
}

/** Forget the kept answer: the box refused this tab's session (it may have been reset), so
 * the next page load asks it again whether set-up is running. */
export function forgetFirstRun(): void {
  try {
    window.sessionStorage.removeItem(SETTLED_KEY);
  } catch {
    // Nothing was kept in a browser that keeps nothing.
  }
}

export async function firstRunState(fetcher: Fetch = defaultFetch): Promise<FirstRunState> {
  const known = settled();
  if (known !== null) {
    return known;
  }
  let answer;
  try {
    answer = await within(bootstrap.request_ms, (signal) => send(fetcher, 'GET', '/v1/first-run', null, null, signal));
  } catch {
    // No answer at all: the service is still starting (or stopped); never the token login.
    return 'starting';
  }
  if (answer.status === GONE) {
    settle();
    return 'finished';
  }
  // No wizard on this door (it does not serve the route, or does not know it): the token login.
  if (answer.status === NOT_HERE || answer.status === NOT_KNOWN) {
    return 'none';
  }
  if (answer.status !== OK) {
    return 'starting';
  }
  const step: unknown = typeof answer.value === 'object' && answer.value !== null ? Reflect.get(answer.value, 'step') : null;
  if (step === 'admin' || step === 'recovery') { return step; }
  return 'starting';
}

export async function createAdmin(code: string, name: string, password: string, fetcher: Fetch = defaultFetch): Promise<Signed> {
  const value = await ok(fetcher, '/v1/first-run/admin', { code, name, password }, null);
  return { token: field(value, 'token'), name: field(value, 'name') };
}

/** The recovery key, read: the engine gives the same key on every read until set-up ends. */
export async function readRecoveryKey(token: string, fetcher: Fetch = defaultFetch): Promise<string> {
  return field(await ok(fetcher, '/v1/first-run/recovery', null, token, 'GET'), 'key');
}

/** A whole number above zero the box said under `key`; null when it said none. */
export function count(value: unknown, key: string): number | null {
  if (typeof value !== 'object' || value === null) {
    return null;
  }
  const found: unknown = Reflect.get(value, key);
  return typeof found === 'number' && Number.isInteger(found) && found > 0 ? found : null;
}

/** What the first run checks, from its settings: the one-time code's digits and the shortest
 * password, in characters. Each is null when not told (then the box alone checks it). */
export interface FirstRunRules {
  readonly codeDigits: number | null;
  readonly passwordChars: number | null;
}

export async function firstRunRules(fetcher: Fetch = defaultFetch): Promise<FirstRunRules> {
  try {
    const answer = await send(fetcher, 'GET', '/v1/first-run', null, null);
    const value = answer.status === OK ? answer.value : null;
    return { codeDigits: count(value, 'code_digits'), passwordChars: count(value, 'password_chars') };
  } catch {
    return { codeDigits: null, passwordChars: null };
  }
}

/** A GET before any session: the answer when it is 200, else null. */
export async function read(fetcher: Fetch, path: string): Promise<unknown> {
  try {
    const answer = await send(fetcher, 'GET', path, null, null);
    return answer.status === OK ? answer.value : null;
  } catch {
    return null;
  }
}

export async function finishFirstRun(token: string, fetcher: Fetch = defaultFetch): Promise<void> {
  await ok(fetcher, '/v1/first-run/finish', { stored: true }, token);
  settle();
}

export async function signIn(name: string, password: string, fetcher: Fetch = defaultFetch): Promise<Signed> {
  let value: unknown;
  try {
    value = await ok(fetcher, '/v1/login', { name, password }, null);
  } catch (error) {
    // Refused: the box may have been reset since it said set-up was over; ask it again next.
    if (error instanceof FirstRunRefused) { forgetFirstRun(); }
    throw error;
  }
  return { token: field(value, 'token'), name: field(value, 'name') };
}

export { ok as postJson, field as textField };
