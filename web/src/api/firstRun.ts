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

export async function firstRunState(fetcher: Fetch = defaultFetch): Promise<FirstRunState> {
  let answer;
  try {
    answer = await within(bootstrap.request_ms, (signal) => send(fetcher, 'GET', '/v1/first-run', null, null, signal));
  } catch {
    // No answer at all: the service is still starting (or stopped); never the token login.
    return 'starting';
  }
  if (answer.status === GONE) {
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

/** How many digits the one-time code has (the first run's settings); null when not told. */
export async function codeDigits(fetcher: Fetch = defaultFetch): Promise<number | null> {
  try {
    const answer = await send(fetcher, 'GET', '/v1/first-run', null, null);
    if (answer.status !== OK || typeof answer.value !== 'object' || answer.value === null) {
      return null;
    }
    const digits: unknown = Reflect.get(answer.value, 'code_digits');
    return typeof digits === 'number' && Number.isInteger(digits) && digits > 0 ? digits : null;
  } catch {
    return null;
  }
}

export async function finishFirstRun(token: string, fetcher: Fetch = defaultFetch): Promise<void> {
  await ok(fetcher, '/v1/first-run/finish', { stored: true }, token);
}

export async function signIn(name: string, password: string, fetcher: Fetch = defaultFetch): Promise<Signed> {
  const value = await ok(fetcher, '/v1/login', { name, password }, null);
  return { token: field(value, 'token'), name: field(value, 'name') };
}
