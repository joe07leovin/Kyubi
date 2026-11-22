// The first run of a box and password sign-in: the only calls made before a session exists.
// Same origin; the browser keeps the session token only in this tab.
import { Unreachable, type Fetch } from './client';
import { after } from '../lib/timers';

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
const ACCEPTED = 202;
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
  /** Its name as people say it, from its card; the id when the card gives none. */
  readonly title: string;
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
  return list
    .filter((c): c is PluginCard => typeof c === 'object' && c !== null && typeof Reflect.get(c, 'id') === 'string')
    .map((c) => ({ ...c, title: typeof c.title === 'string' && c.title !== '' ? c.title : c.id }));
}

/** The packages offered, and how many rows the list shows at once. */
export interface PluginOffer { readonly cards: readonly PluginCard[]; readonly pageItems: number }

/** The packages offered; null when this box offers none (the step is left out). */
export async function plugins(token: string, fetcher: Fetch = defaultFetch): Promise<PluginOffer | null> {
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
  const offered = cards(answer.value);
  return { cards: offered, pageItems: pageItems(answer.value, offered.length) };
}

/** How many rows the connector list shows at once: the screens' page size the engine sends with
 * the packages, else all of them. */
function pageItems(value: unknown, offered: number): number {
  const given: unknown = typeof value === 'object' && value !== null ? Reflect.get(value, 'page_items') : null;
  return typeof given === 'number' && Number.isInteger(given) && given > 0 ? given : offered;
}

/** What became of one chosen package. */
export type PluginOutcome = 'waiting' | 'installed' | 'already_installed' | 'refused' | 'failed';
export interface PluginResult {
  readonly id: string;
  readonly result: PluginOutcome;
  /** Why, for refused and failed. */
  readonly reason: string | null;
}
/** The first run's install job: one result per chosen package. */
export interface InstallJob {
  readonly job: string;
  readonly done: boolean;
  readonly results: readonly PluginResult[];
}

const OUTCOMES: readonly PluginOutcome[] = ['waiting', 'installed', 'already_installed', 'refused', 'failed'];

function installJob(value: unknown): InstallJob {
  const get = (key: string): unknown => (typeof value === 'object' && value !== null ? Reflect.get(value, key) : null);
  const list = get('results');
  const job = get('job');
  const done = get('done');
  if (typeof job !== 'string' || typeof done !== 'boolean' || !Array.isArray(list)) {
    throw new FirstRunRefused('unavailable');
  }
  const results = list.map((item: unknown): PluginResult => {
    const id: unknown = typeof item === 'object' && item !== null ? Reflect.get(item, 'id') : null;
    const result: unknown = typeof item === 'object' && item !== null ? Reflect.get(item, 'result') : null;
    const reason: unknown = typeof item === 'object' && item !== null ? Reflect.get(item, 'reason') : null;
    const outcome = OUTCOMES.find((o) => o === result);
    if (typeof id !== 'string' || outcome === undefined) {
      throw new FirstRunRefused('unavailable');
    }
    return { id, result: outcome, reason: typeof reason === 'string' ? reason : null };
  });
  return { job, done, results };
}

/** How often the install job is asked about, and how many times at most (ten minutes). */
const JOB_POLL_MS = 500;
const JOB_POLLS = 1200;

const pause = (ms: number) => new Promise<void>((resolve) => { after(ms, resolve); });

/**
 * Install the ticked packages (only those). The front door answers at once with a job; it is
 * asked about until it is done, `onProgress` seeing each state. The results, one per package.
 */
export async function installPlugins(token: string, ids: readonly string[], fetcher: Fetch = defaultFetch, onProgress: (job: InstallJob) => void = () => undefined, wait: (ms: number) => Promise<void> = pause): Promise<readonly PluginResult[]> {
  const started = await send(fetcher, 'POST', '/v1/first-run/plugins', { install: ids }, token);
  if (started.status !== ACCEPTED) {
    let word = 'unavailable';
    try {
      word = field(started.value, 'error');
    } catch {
      // As "not available".
    }
    throw new FirstRunRefused(word);
  }
  let job = installJob(started.value);
  onProgress(job);
  for (let asked = 0; !job.done; asked += 1) {
    if (asked >= JOB_POLLS) {
      throw new FirstRunRefused('unavailable');
    }
    await wait(JOB_POLL_MS);
    const answer = await send(fetcher, 'GET', '/v1/first-run/plugins/job', null, token);
    if (answer.status !== OK) {
      let word = 'unavailable';
      try {
        word = field(answer.value, 'error');
      } catch {
        // As "not available".
      }
      throw new FirstRunRefused(word);
    }
    job = installJob(answer.value);
    onProgress(job);
  }
  return job.results;
}

export async function finishFirstRun(token: string, fetcher: Fetch = defaultFetch): Promise<void> {
  await ok(fetcher, '/v1/first-run/finish', { stored: true }, token);
}

export async function signIn(name: string, password: string, fetcher: Fetch = defaultFetch): Promise<Signed> {
  const value = await ok(fetcher, '/v1/login', { name, password }, null);
  return { token: field(value, 'token'), name: field(value, 'name') };
}
