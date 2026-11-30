// The security-key ceremony in the browser: what a review's challenge asks the key to do, the
// WebAuthn options built from it (a roaming key, its PIN required, only the keys the signed
// policy names), the answer handed back, and every refusal in plain words. The key signs a
// digest the front door supplies; the screen shows the facts and that digest side by side.
import type { KeyAnswer, Signing } from '../api/types';

/** Why the browser cannot sign here, or why a touch did not sign. */
export type KeyRefusal =
  | 'no_site' // the site has no name yet
  | 'ip' // opened by an IP address
  | 'insecure' // not https
  | 'other_name' // opened by another name than the site's
  | 'no_webauthn' // the browser has no security-key support
  | 'cancelled' // the person cancelled, or the key timed out
  | 'already' // this key is registered already
  | 'failed'; // the key or browser refused for another reason

/** Where the page is open, as the browser says. */
export interface Place { readonly hostname: string; readonly secure: boolean; readonly webauthn: boolean }

/** Characters in one base64 group. */
const GROUP = 4;
const IPV4 = /^\d{1,3}(\.\d{1,3}){3}$/;

/** Whether `hostname` is an IP address (v4, or v6 in brackets or bare). */
export function isAddress(hostname: string): boolean {
  return IPV4.test(hostname) || hostname.includes(':') || hostname.startsWith('[');
}

/** The refusal before any key is asked, or null when this page may sign for `site`. */
export function placeRefusal(place: Place, site: string | null): KeyRefusal | null {
  if (site === null) { return 'no_site'; }
  if (isAddress(place.hostname)) { return 'ip'; }
  if (!place.secure) { return 'insecure'; }
  if (place.hostname.toLowerCase() !== site.toLowerCase()) { return 'other_name'; }
  if (!place.webauthn) { return 'no_webauthn'; }
  return null;
}

/** This page's place. */
export function here(): Place {
  return {
    hostname: window.location.hostname,
    secure: window.isSecureContext,
    webauthn: typeof window.PublicKeyCredential === 'function' && typeof navigator.credentials === 'object',
  };
}

export function fromBase64url(text: string): Uint8Array<ArrayBuffer> {
  const padded = text.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((GROUP - (text.length % GROUP)) % GROUP);
  const raw = atob(padded);
  const out = new Uint8Array(raw.length);
  for (let i = 0; i < raw.length; i += 1) { out[i] = raw.charCodeAt(i); }
  return out;
}

export function toBase64url(bytes: BufferSource): string {
  const view = ArrayBuffer.isView(bytes) ? new Uint8Array(bytes.buffer, bytes.byteOffset, bytes.byteLength) : new Uint8Array(bytes);
  let raw = '';
  for (const b of view) { raw += String.fromCharCode(b); }
  return btoa(raw).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

/** COSE algorithms a roaming key may register with: ES256 and Ed25519, as the gateway checks. */
const ES256 = -7;
const EDDSA = -8;
const ALGORITHMS = [ES256, EDDSA] as const;

/** `navigator.credentials.get` options for `signing`: its challenge, the site, the policy's keys, PIN required. */
export function requestOptions(signing: Signing, timeout: number): PublicKeyCredentialRequestOptions {
  return {
    challenge: fromBase64url(signing.challenge),
    rpId: signing.site,
    allowCredentials: signing.keys.map((id) => ({ type: 'public-key', id: fromBase64url(id), transports: ['usb', 'nfc'] })),
    userVerification: 'required',
    timeout,
  };
}

/** `navigator.credentials.create` options for a registration: a roaming key only, PIN required, no attestation. */
export function creationOptions(signing: Signing, timeout: number): PublicKeyCredentialCreationOptions {
  const person = signing.register ?? { name: '', handle: '' };
  return {
    challenge: fromBase64url(signing.challenge),
    rp: { id: signing.site, name: signing.site },
    user: { id: fromBase64url(person.handle), name: person.name, displayName: person.name },
    pubKeyCredParams: ALGORITHMS.map((alg) => ({ type: 'public-key', alg })),
    authenticatorSelection: { authenticatorAttachment: 'cross-platform', userVerification: 'required', residentKey: 'discouraged', requireResidentKey: false },
    attestation: 'none',
    excludeCredentials: signing.keys.map((id) => ({ type: 'public-key', id: fromBase64url(id), transports: ['usb', 'nfc'] })),
    timeout,
  };
}

/** A browser error as a refusal a person can act on. */
export function refusalOf(error: unknown): KeyRefusal {
  const name = error instanceof DOMException || error instanceof Error ? error.name : '';
  if (name === 'NotAllowedError' || name === 'AbortError') { return 'cancelled'; }
  if (name === 'InvalidStateError') { return 'already'; }
  if (name === 'SecurityError') { return 'other_name'; }
  if (name === 'NotSupportedError') { return 'no_webauthn'; }
  return 'failed';
}

/** The credentials port the ceremony calls (the browser's, or a test's). */
export interface Credentials {
  get(options: CredentialRequestOptions): Promise<unknown>;
  create(options: CredentialCreationOptions): Promise<unknown>;
}

/** Ask the key to sign or register for `signing`; the answer for the front door, or the refusal. */
export async function touchKey(credentials: Credentials, signing: Signing, timeout: number, place: Place): Promise<KeyAnswer | KeyRefusal> {
  const refused = placeRefusal(place, signing.site);
  if (refused !== null) { return refused; }
  try {
    if (signing.register !== null) {
      const made = await credentials.create({ publicKey: creationOptions(signing, timeout) });
      const response = responseOf(made);
      const attestation = bytesAt(response, 'attestationObject');
      const client = bytesAt(response, 'clientDataJSON');
      const id = idOf(made);
      if (id === null || attestation === null || client === null) { return 'failed'; }
      return { kind: 'registered', credential: id, attestation: toBase64url(attestation), client_data: toBase64url(client) };
    }
    const got = await credentials.get({ publicKey: requestOptions(signing, timeout) });
    const response = responseOf(got);
    const data = bytesAt(response, 'authenticatorData');
    const client = bytesAt(response, 'clientDataJSON');
    const signature = bytesAt(response, 'signature');
    const id = idOf(got);
    if (id === null || data === null || client === null || signature === null) { return 'failed'; }
    return { kind: 'signed', credential: id, authenticator_data: toBase64url(data), client_data: toBase64url(client), signature: toBase64url(signature) };
  } catch (error) {
    return refusalOf(error);
  }
}

/** The credential's response, read by shape (the browser's class, or a test's plain object). */
function responseOf(credential: unknown): object | null {
  if (typeof credential !== 'object' || credential === null || !('response' in credential)) { return null; }
  const response: unknown = credential.response;
  return typeof response === 'object' && response !== null ? response : null;
}

/** The bytes the response holds under `field`, or null. */
function bytesAt(response: object | null, field: string): ArrayBuffer | null {
  if (response === null || !(field in response)) { return null; }
  const value: unknown = Reflect.get(response, field);
  // By its tag, not `instanceof`: a buffer from another realm (a frame, a test) is a buffer too.
  if (ArrayBuffer.isView(value)) { return new Uint8Array(value.buffer, value.byteOffset, value.byteLength).slice().buffer; }
  return isBuffer(value) ? new Uint8Array(value).slice().buffer : null;
}

/** The credential's id (base64url), or null. */
function idOf(credential: unknown): string | null {
  if (typeof credential !== 'object' || credential === null || !('id' in credential)) { return null; }
  const id: unknown = credential.id;
  return typeof id === 'string' ? id : null;
}

function isBuffer(value: unknown): value is ArrayBuffer {
  return Object.prototype.toString.call(value) === '[object ArrayBuffer]';
}

/** Whether a touch gave an answer. */
export function isAnswer(value: KeyAnswer | KeyRefusal): value is KeyAnswer {
  return typeof value === 'object';
}

/** The ceremony's state on a screen: nothing, a review waiting to be signed, the key being asked, sent. */
export type Ceremony =
  | { readonly step: 'idle' }
  | { readonly step: 'confirm'; readonly signing: Signing }
  | { readonly step: 'touch'; readonly signing: Signing }
  | { readonly step: 'sending' }
  | { readonly step: 'refused'; readonly signing: Signing | null; readonly why: KeyRefusal };

export type CeremonyEvent =
  | { readonly kind: 'reviewed'; readonly signing: Signing }
  | { readonly kind: 'sign' }
  | { readonly kind: 'answered' }
  | { readonly kind: 'refused'; readonly why: KeyRefusal }
  | { readonly kind: 'done' }
  | { readonly kind: 'cancel' };

/** The next ceremony state: confirm what is signed, touch the key, send; a refusal keeps the facts to try again. */
export function next(state: Ceremony, event: CeremonyEvent): Ceremony {
  switch (event.kind) {
    case 'reviewed': return { step: 'confirm', signing: event.signing };
    case 'sign': {
      const signing = state.step === 'confirm' || state.step === 'refused' ? state.signing : null;
      return signing === null ? state : { step: 'touch', signing };
    }
    case 'answered': return state.step === 'touch' ? { step: 'sending' } : state;
    case 'refused': return { step: 'refused', signing: 'signing' in state ? state.signing : null, why: event.why };
    case 'done':
    case 'cancel': return { step: 'idle' };
  }
}
