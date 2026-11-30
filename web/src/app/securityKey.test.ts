import { describe, expect, it, vi } from 'vitest';
import type { Signing } from '../api/types';
import { en } from '../strings/en';
import { refusalText } from './SignWithKey';
import { creationOptions, fromBase64url, isAddress, next, placeRefusal, refusalOf, requestOptions, toBase64url, touchKey, type Ceremony } from './securityKey';

const site = 'kyubi.plant.example';
const good = { hostname: site, secure: true, webauthn: true };
const signing: Signing = {
  challenge: 'AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8', site, keys: ['Y3JlZA'], register: null,
  what: { kind: 'write', action: 'approve', point: 'speed-sp', value: -5.5, unit: 'rpm', by: 'consumer-a', expires_at_ms: 1 },
  digest: 'ab'.repeat(32),
};
const bytes = (text: string) => new TextEncoder().encode(text).buffer;

describe('where a page may sign', () => {
  it('refuses an IP address, plain http, another name, a missing site name or no key support, in that order', () => {
    expect(placeRefusal(good, site)).toBeNull();
    expect(placeRefusal({ ...good, hostname: 'KYUBI.plant.example' }, site)).toBeNull();
    for (const address of ['192.168.1.20', '127.0.0.1', '[::1]', 'fe80::1']) {
      expect(isAddress(address)).toBe(true);
      expect(placeRefusal({ ...good, hostname: address }, site)).toBe('ip');
    }
    expect(isAddress('kyubi.local')).toBe(false);
    expect(placeRefusal({ ...good, secure: false }, site)).toBe('insecure');
    expect(placeRefusal({ ...good, hostname: 'other.example' }, site)).toBe('other_name');
    expect(placeRefusal(good, null)).toBe('no_site');
    expect(placeRefusal({ ...good, webauthn: false }, site)).toBe('no_webauthn');
  });
  it('says each refusal in plain words, naming the site to open', () => {
    expect(refusalText('ip', site)).toBe(`Open Kyubi by its site name to sign: https://${site}. Security keys never sign for an IP address.`);
    expect(refusalText('other_name', site)).toContain(site);
    for (const why of ['no_site', 'insecure', 'no_webauthn', 'cancelled', 'already', 'failed'] as const) {
      const text = refusalText(why, site);
      expect(text.length).toBeGreaterThan(20);
      expect(text).not.toMatch(/Error|undefined|null/u);
    }
  });
  it('turns the browser\'s errors into refusals a person can act on', () => {
    expect(refusalOf(new DOMException('x', 'NotAllowedError'))).toBe('cancelled');
    expect(refusalOf(new DOMException('x', 'InvalidStateError'))).toBe('already');
    expect(refusalOf(new DOMException('x', 'SecurityError'))).toBe('other_name');
    expect(refusalOf(new Error('?'))).toBe('failed');
  });
});

describe('the WebAuthn options', () => {
  it('reads and writes base64url without padding', () => {
    const raw = new Uint8Array([0, 251, 255, 62, 63]);
    expect(toBase64url(raw)).toBe('APv_Pj8');
    expect([...fromBase64url('APv_Pj8')]).toEqual([...raw]);
  });
  it('signs with a key the policy names, its PIN required, for the site and exactly the challenge', () => {
    const options = requestOptions(signing, 1000);
    expect(options.rpId).toBe(site);
    expect(options.userVerification).toBe('required');
    expect(toBase64url(options.challenge)).toBe(signing.challenge);
    expect(options.allowCredentials?.map((c) => toBase64url(c.id))).toEqual(['Y3JlZA']);
  });
  it('registers a roaming key only, PIN required, no attestation, never a key held already', () => {
    const options = creationOptions({ ...signing, register: { name: 'ann', handle: 'aGFuZGxl' } }, 1000);
    expect(options.authenticatorSelection).toMatchObject({ authenticatorAttachment: 'cross-platform', userVerification: 'required', residentKey: 'discouraged' });
    expect(options.attestation).toBe('none');
    expect(options.rp.id).toBe(site);
    expect(options.user.name).toBe('ann');
    expect(options.pubKeyCredParams.map((p) => p.alg)).toEqual([-7, -8]);
    expect(options.excludeCredentials).toHaveLength(1);
  });
});

describe('one touch', () => {
  it('never asks the key where the page cannot sign', async () => {
    const credentials = { get: vi.fn(), create: vi.fn() };
    expect(await touchKey(credentials, signing, 1000, { ...good, hostname: '10.0.0.5' })).toBe('ip');
    expect(credentials.get).not.toHaveBeenCalled();
  });
  it('hands back the signature as the browser gave it', async () => {
    const response = { authenticatorData: bytes('a'), clientDataJSON: bytes('c'), signature: bytes('s') };
    const get = vi.fn<(options: CredentialRequestOptions) => Promise<unknown>>().mockResolvedValue({ id: 'Y3JlZA', type: 'public-key', response });
    const credentials = { get, create: vi.fn() };
    expect(await touchKey(credentials, signing, 1000, good)).toEqual({ kind: 'signed', credential: 'Y3JlZA', authenticator_data: 'YQ', client_data: 'Yw', signature: 'cw' });
    const asked = get.mock.calls[0]?.[0];
    expect(asked?.publicKey?.userVerification).toBe('required');
  });
  it('hands back a new key\'s registration', async () => {
    const response = { attestationObject: bytes('o'), clientDataJSON: bytes('c') };
    const credentials = { get: vi.fn(), create: vi.fn().mockResolvedValue({ id: 'bmV3', type: 'public-key', response }) };
    expect(await touchKey(credentials, { ...signing, register: { name: 'ann', handle: 'aA' } }, 1000, good)).toEqual({ kind: 'registered', credential: 'bmV3', attestation: 'bw', client_data: 'Yw' });
  });
  it('says a cancelled or timed-out touch, and an answer of the wrong shape, as refusals', async () => {
    const cancelled = { get: vi.fn().mockRejectedValue(new DOMException('no', 'NotAllowedError')), create: vi.fn() };
    expect(await touchKey(cancelled, signing, 1000, good)).toBe('cancelled');
    const empty = { get: vi.fn().mockResolvedValue(null), create: vi.fn() };
    expect(await touchKey(empty, signing, 1000, good)).toBe('failed');
  });
});

describe('the ceremony', () => {
  it('confirms what is signed, touches the key once, sends, and keeps the facts after a refusal', () => {
    let state: Ceremony = { step: 'idle' };
    state = next(state, { kind: 'sign' });
    expect(state.step).toBe('idle');
    state = next(state, { kind: 'reviewed', signing });
    expect(state).toEqual({ step: 'confirm', signing });
    state = next(state, { kind: 'answered' });
    expect(state.step).toBe('confirm');
    state = next(state, { kind: 'sign' });
    expect(state).toEqual({ step: 'touch', signing });
    state = next(state, { kind: 'refused', why: 'cancelled' });
    expect(state).toEqual({ step: 'refused', signing, why: 'cancelled' });
    state = next(state, { kind: 'sign' });
    expect(state.step).toBe('touch');
    state = next(state, { kind: 'answered' });
    expect(state.step).toBe('sending');
    expect(next(state, { kind: 'done' }).step).toBe('idle');
    expect(next({ step: 'confirm', signing }, { kind: 'cancel' }).step).toBe('idle');
  });
  it('has a word for every kind of thing a key signs', () => {
    expect(en.keys.write('approve')).toBe('Approve this write and send it');
    expect(en.keys.valueWith(-5.5, 'rpm')).toContain('rpm');
  });
});
