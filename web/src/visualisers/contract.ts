// Visualiser contract, version 1. A visualiser is a package: a page that runs in a sandboxed
// frame (`sandbox="allow-scripts"`, no same origin, no network) and talks to the screen only by
// these messages. It never sees the log, other packages, cookies or the person's token; the
// screen asks the engine for the data the visualiser declared, for the signals and range the
// person chose, and hands it over. Shipped visualisers use exactly this contract.

/** The contract word every message and manifest carries. */
export const CONTRACT = 'visualiser-v1';

/** What a visualiser may take: the engine API read sides it is allowed to receive. */
export const TAKES = ['time_series', 'latest_table'] as const;
export type Take = (typeof TAKES)[number];

/** Limits on what crosses the frame boundary; a message past them is dropped, never read. */
export const LIMITS = {
  /** Largest message from a visualiser, in characters of its JSON. */
  messageChars: 16_384,
  /** Most messages a visualiser may send in one second; more are dropped. */
  messagesPerSecond: 20,
  /** Longest id, title or setting text in a manifest. */
  textChars: 128,
  /** Most settings a visualiser may declare. */
  settings: 32,
} as const;

/** One setting a visualiser declares; the screen draws it and keeps the person's choice. */
export interface SettingSchema {
  readonly id: string;
  readonly label: string;
  readonly kind: 'boolean' | 'choice';
  readonly options?: readonly string[];
  readonly default: string | boolean;
}

/** A visualiser package's manifest. */
export interface Manifest {
  readonly id: string;
  readonly version: string;
  readonly title: string;
  readonly publisher: string;
  readonly contract: typeof CONTRACT;
  /** The data it takes; the screen gives it nothing else. */
  readonly takes: readonly Take[];
  readonly settings: readonly SettingSchema[];
  /** Network wanted; never granted unless an admin allowed it (not in this version). */
  readonly network: boolean;
  /** The page, relative to the package folder. */
  readonly entry: string;
  /** SHA-256 of the entry page, which pins the content-hashed files it loads. */
  readonly sha256: string;
}

/** Signals as the screen describes them to a visualiser: identity, label and unit. */
export interface SignalLabel {
  readonly source: string;
  readonly address: string;
  readonly label: string;
  readonly unit: string | null;
}

/** Messages from the screen to a visualiser. */
export type ToVisualiser =
  | { readonly kyubi: typeof CONTRACT; readonly type: 'init'; readonly theme: Readonly<Record<string, string>>; readonly settings: Readonly<Record<string, string | boolean>> }
  | { readonly kyubi: typeof CONTRACT; readonly type: 'data'; readonly request: number; readonly take: Take; readonly signals: readonly SignalLabel[]; readonly from_ms: number | null; readonly to_ms: number | null; readonly now_ms: number; readonly data: unknown }
  | { readonly kyubi: typeof CONTRACT; readonly type: 'refused'; readonly request: number; readonly reason: string };

/** Messages from a visualiser to the screen. */
export type FromVisualiser =
  | { readonly kyubi: typeof CONTRACT; readonly type: 'ready' }
  | { readonly kyubi: typeof CONTRACT; readonly type: 'request'; readonly request: number; readonly take: Take };

/** Fields of a 'ready' and of a 'request' message: no other field is accepted. */
const READY_FIELDS = 2;
const REQUEST_FIELDS = 4;
const SECOND_MS = 1000;

const ID = /^[a-z0-9][a-z0-9-]{0,63}$/;
const VERSION = /^[0-9]+\.[0-9]+\.[0-9]+$/;
const SHA256 = /^[0-9a-f]{64}$/;
const ENTRY = /^[a-z0-9][a-z0-9._-]{0,63}\.html$/;

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);
const plainText = (value: unknown): value is string => typeof value === 'string' && value.length > 0 && value.length <= LIMITS.textChars && !/[\p{Cc}]/u.test(value);
const isTake = (value: unknown): value is Take => TAKES.some((take) => take === value);

function setting(value: unknown): SettingSchema | null {
  if (!isRecord(value) || !plainText(value.id) || !ID.test(value.id) || !plainText(value.label)) { return null; }
  if (value.kind === 'boolean' && typeof value.default === 'boolean') {
    return { id: value.id, label: value.label, kind: 'boolean', default: value.default };
  }
  const options: unknown = value.options;
  const chosen: unknown = value.default;
  if (value.kind === 'choice' && Array.isArray(options) && options.length > 0 && options.length <= LIMITS.settings && options.every(plainText) && typeof chosen === 'string' && options.includes(chosen)) {
    return { id: value.id, label: value.label, kind: 'choice', options, default: chosen };
  }
  return null;
}

/** A manifest exactly as the contract allows, or null: an unknown contract, kind of data,
 * field or shape is refused, never guessed. */
export function manifest(value: unknown): Manifest | null {
  if (!isRecord(value) || value.contract !== CONTRACT) { return null; }
  const { id, version, title, publisher, takes, settings, network, entry, sha256 } = value;
  if (!plainText(id) || !ID.test(id) || typeof version !== 'string' || !VERSION.test(version) || !plainText(title) || !plainText(publisher)) { return null; }
  const declaredTakes: unknown = takes;
  if (!Array.isArray(declaredTakes) || declaredTakes.length === 0 || !declaredTakes.every(isTake) || typeof network !== 'boolean') { return null; }
  if (typeof entry !== 'string' || !ENTRY.test(entry) || typeof sha256 !== 'string' || !SHA256.test(sha256)) { return null; }
  if (!Array.isArray(settings) || settings.length > LIMITS.settings) { return null; }
  const declared = settings.map(setting).filter((s): s is SettingSchema => s !== null);
  if (declared.length !== settings.length) { return null; }
  const allowed = new Set(['id', 'version', 'title', 'publisher', 'contract', 'takes', 'settings', 'network', 'entry', 'sha256']);
  if (Object.keys(value).some((key) => !allowed.has(key))) { return null; }
  return { id, version, title, publisher, contract: CONTRACT, takes: declaredTakes, settings: declared, network, entry, sha256 };
}

/** The installed visualisers: a catalogue of manifests; a bad entry is left out, not fatal. */
export function catalogue(value: unknown): readonly Manifest[] {
  if (!isRecord(value) || value.contract !== CONTRACT || !Array.isArray(value.visualisers)) { return []; }
  const seen = new Set<string>();
  return value.visualisers.map(manifest).filter((m): m is Manifest => {
    if (m === null || seen.has(m.id)) { return false; }
    seen.add(m.id);
    return true;
  });
}

/** A message from a visualiser, checked against the contract and what it declared, or null. */
export function fromVisualiser(data: unknown, declared: Manifest): FromVisualiser | null {
  let size: number;
  try { size = JSON.stringify(data).length; } catch { return null; }
  if (size > LIMITS.messageChars || !isRecord(data) || data.kyubi !== CONTRACT) { return null; }
  const fields = Object.keys(data).length;
  if (data.type === 'ready' && fields === READY_FIELDS) { return { kyubi: CONTRACT, type: 'ready' }; }
  const request: unknown = data.request;
  if (data.type === 'request' && fields === REQUEST_FIELDS && typeof request === 'number' && Number.isSafeInteger(request) && request >= 0 && isTake(data.take) && declared.takes.includes(data.take)) {
    return { kyubi: CONTRACT, type: 'request', request, take: data.take };
  }
  return null;
}

/** At most `perSecond` events in any one second; the rest are refused. */
export function rateLimiter(perSecond: number, now: () => number = () => performance.now()): () => boolean {
  const times: number[] = [];
  return () => {
    const at = now();
    while (times.length > 0 && at - (times[0] ?? at) >= SECOND_MS) { times.shift(); }
    if (times.length >= perSecond) { return false; }
    times.push(at);
    return true;
  };
}
