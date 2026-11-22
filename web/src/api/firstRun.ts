// The first run of a box and password sign-in: the only calls made before a session exists.
// Same origin; the browser keeps the session token only in this tab.
import { Unreachable, type Fetch } from './client';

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

async function send(fetcher: Fetch, method: 'GET' | 'POST', path: string, body: unknown, token: string | null): Promise<{ readonly status: number; readonly value: unknown }> {
  const headers: Record<string, string> = { 'Content-Type': 'application/json' };
  if (token !== null) {
    headers.Authorization = `Bearer ${token}`;
  }
  let response: Response;
  try {
    response = await fetcher(path, { method, headers, body: method === 'GET' ? null : JSON.stringify(body), credentials: 'omit', cache: 'no-store' });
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

async function ok(fetcher: Fetch, path: string, body: unknown, token: string | null): Promise<unknown> {
  const answer = await send(fetcher, 'POST', path, body, token);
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
    answer = await send(fetcher, 'GET', '/v1/first-run', null, null);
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
  const step = field(answer.value, 'step');
  return step === 'recovery' ? 'recovery' : 'admin';
}

export async function createAdmin(code: string, name: string, password: string, fetcher: Fetch = defaultFetch): Promise<Signed> {
  const value = await ok(fetcher, '/v1/first-run/admin', { code, name, password }, null);
  return { token: field(value, 'token'), name: field(value, 'name') };
}

export async function recoveryKey(token: string, fetcher: Fetch = defaultFetch): Promise<string> {
  return field(await ok(fetcher, '/v1/first-run/recovery', null, token), 'key');
}

/** A package that came with the program, as the first run offers it (its card is data). */
export interface PluginCard {
  readonly id: string;
  readonly version: string;
  /** What it connects: plant, business or out. */
  readonly group: 'plant' | 'business' | 'out';
  readonly description: string;
  readonly icon: readonly string[];
  readonly tags: readonly string[];
  /** Ticked to start with: suggested for this box's role, or already installed. */
  readonly ticked: boolean;
  readonly installed: boolean;
}

function cards(value: unknown): readonly PluginCard[] {
  const list: unknown = typeof value === 'object' && value !== null ? Reflect.get(value, 'plugins') : null;
  if (!Array.isArray(list)) {
    throw new FirstRunRefused('unavailable');
  }
  return list.filter((c): c is PluginCard => typeof c === 'object' && c !== null && typeof Reflect.get(c, 'id') === 'string');
}

/** The packages offered; null when this box offers none (the step is left out). */
export async function plugins(token: string, fetcher: Fetch = defaultFetch): Promise<readonly PluginCard[] | null> {
  const answer = await send(fetcher, 'GET', '/v1/first-run/plugins', null, token);
  if (answer.status === NOT_HERE || answer.status === NOT_KNOWN) {
    return null;
  }
  if (answer.status !== OK) {
    let word = 'unavailable';
    try {
      word = field(answer.value, 'error');
    } catch {
      // As "not available".
    }
    throw new FirstRunRefused(word);
  }
  return cards(answer.value);
}

/** Install the ticked packages (only those); the ids installed now. */
export async function installPlugins(token: string, ids: readonly string[], fetcher: Fetch = defaultFetch): Promise<readonly string[]> {
  const value = await ok(fetcher, '/v1/first-run/plugins', { install: ids }, token);
  const list: unknown = typeof value === 'object' && value !== null ? Reflect.get(value, 'installed') : null;
  return Array.isArray(list) ? list.filter((x): x is string => typeof x === 'string') : [];
}

export async function finishFirstRun(token: string, fetcher: Fetch = defaultFetch): Promise<void> {
  await ok(fetcher, '/v1/first-run/finish', { stored: true }, token);
}

export async function signIn(name: string, password: string, fetcher: Fetch = defaultFetch): Promise<Signed> {
  const value = await ok(fetcher, '/v1/login', { name, password }, null);
  return { token: field(value, 'token'), name: field(value, 'name') };
}
