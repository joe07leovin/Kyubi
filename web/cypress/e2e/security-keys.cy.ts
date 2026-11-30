// Signed approvals walked in the browser against the fake engine. The key is a stub of
// navigator.credentials installed in the page: Chrome's DevTools virtual authenticator registers
// in this runner's browser (Electron) but refuses every `get` that requires the PIN, so a real
// virtual key cannot be used for signing here. The stub answers exactly the options the page
// asks for (and the walk checks those options: a roaming key, PIN required, no attestation, the
// policy's keys, the site's name), with client data over the review's challenge; the fake engine
// checks each answer's ceremony, challenge and key. The signature checks themselves are the
// write gateway's, tested in Rust with software keys.
// Run: python3 tools/first-slice/check_web.py --spec cypress/e2e/security-keys.cy.ts
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

const k = en.keys;
const w = en.writes;
// The simulated site is named `localhost`: the walk opens the same fake engine by that name,
// and the refusal check by its IP address (the runner's address).
const byName = String(Cypress.config('baseUrl')).replace('127.0.0.1', 'localhost');

/** The options the page asked the key with, newest last. */
const asked: { readonly ceremony: 'create' | 'get'; readonly options: PublicKeyCredentialCreationOptions | PublicKeyCredentialRequestOptions }[] = [];

function b64(bytes: ArrayBuffer | ArrayBufferView): string {
  const view = ArrayBuffer.isView(bytes) ? new Uint8Array(bytes.buffer, bytes.byteOffset, bytes.byteLength) : new Uint8Array(bytes);
  return btoa(String.fromCharCode(...view)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

/** A roaming key held in the page: registers once, then signs for its own credential only. */
function stubKey() {
  cy.window().then((win) => {
    const id = new TextEncoder().encode('stub-key');
    const client = (type: string, challenge: BufferSource) => new TextEncoder().encode(JSON.stringify({ type, challenge: b64(challenge), origin: win.location.origin })).buffer;
    const key = {
      create: (o: CredentialCreationOptions) => {
        const options = o.publicKey;
        if (options === undefined) { return Promise.reject(new DOMException('no options', 'NotSupportedError')); }
        asked.push({ ceremony: 'create', options });
        return Promise.resolve({ id: b64(id), type: 'public-key', response: { attestationObject: new TextEncoder().encode('stub-attestation').buffer, clientDataJSON: client('webauthn.create', options.challenge) } });
      },
      get: (o: CredentialRequestOptions) => {
        const options = o.publicKey;
        if (options === undefined) { return Promise.reject(new DOMException('no options', 'NotSupportedError')); }
        asked.push({ ceremony: 'get', options });
        const held = (options.allowCredentials ?? []).some((c) => b64(c.id) === b64(id));
        if (!held) { return Promise.reject(new DOMException('not this key', 'NotAllowedError')); }
        return Promise.resolve({ id: b64(id), type: 'public-key', response: { authenticatorData: new Uint8Array([5]).buffer, clientDataJSON: client('webauthn.get', options.challenge), signature: new Uint8Array([1]).buffer } });
      },
    };
    Object.defineProperty(win.navigator, 'credentials', { configurable: true, value: key });
  });
}

/** The page asked the key for its PIN, for this site, with a roaming key only. */
function askedAsAKey() {
  cy.then(() => {
    expect(asked.length).to.be.greaterThan(0);
    for (const { ceremony, options } of asked) {
      if (ceremony === 'create' && 'rp' in options) {
        expect(options.rp.id).to.equal('localhost');
        expect(options.authenticatorSelection).to.include({ authenticatorAttachment: 'cross-platform', userVerification: 'required' });
        expect(options.attestation).to.equal('none');
      } else if ('rpId' in options) {
        expect(options.rpId).to.equal('localhost');
        expect(options.userVerification).to.equal('required');
        expect(options.allowCredentials).to.have.length(1);
      }
    }
  });
}

describe('signed approvals by IP address', () => {
  it('refuses to sign when Kyubi is opened by an IP address, and says which name to open', () => {
    login('/#/settings');
    cy.contains('section', k.title).within(() => {
      cy.contains(k.refusals.ip('localhost')).should('be.visible');
    });
    cy.visit('/#/site?tab=writes');
    cy.contains(k.refusals.ip('localhost')).should('be.visible');
  });
});

describe('signed approvals with a security key', { baseUrl: byName }, () => {
  it('registers the first admin, signs the first version, clears the stop, and signs an approval', () => {
    login('/#/settings');
    stubKey();
    cy.contains('section', k.title).within(() => {
      cy.contains(k.notEnrolled).should('be.visible');
      // The first admin: the site's recovery key, then one touch registers the key.
      cy.get('#keys-recovery').type('K7QF-2M9X-VR4D-8HTL-PW3C', { log: false });
      cy.contains('button', k.registerFirst).click();
      cy.contains(k.key('local-operator')).should('be.visible');
      cy.contains('button', k.sign).click();
      // The registration is a change waiting for a signature, never in force before.
      cy.contains(k.firstWaiting).should('be.visible');
      cy.contains(/Adds a security key for local-operator, fingerprint [0-9a-f]{4} /u).should('be.visible');
      cy.contains('button', k.signChange).should('be.disabled');
      cy.contains(k.checkFingerprint).click();
      cy.contains('button', k.signChange).click();
      cy.contains(k.policy(1)).should('be.visible');
      cy.contains('button', k.sign).click();
      cy.contains(k.version(1)).should('be.visible');
      // The kill switch the first start engaged: cleared only by the admin's signature.
      cy.contains(k.stopped(0, 1)).should('be.visible');
      cy.contains('button', k.clear).click();
      cy.contains(k.clearKill).should('be.visible');
      cy.contains('button', k.sign).click();
      cy.contains(k.running).should('be.visible');
    });

    // An approval handed over without a signature is refused, and the request still waits.
    unsignedApproval('w-3');
    // The waiting request: what the key signs is shown in words and as its digest, then signed.
    cy.visit('/#/site?tab=writes');
    stubKey();
    cy.contains('button', w.approve).click();
    cy.contains('section', k.signs).within(() => {
      cy.contains(k.write('approve')).should('be.visible');
      cy.contains(k.valueWith(45, '%')).should('be.visible');
      cy.contains('consumer-a').should('be.visible');
      // Every fact the digest covers: the command, its encoding and both policies too.
      cy.contains('w-3').should('be.visible');
      cy.contains(k.encoding).should('be.visible');
      cy.contains(k.gatewayPolicy).should('be.visible');
      cy.contains(k.approvalPolicy).should('be.visible');
      cy.contains(k.honest).should('be.visible');
      cy.contains('button', k.sign).click();
    });
    cy.contains(w.handed).should('be.visible');
    cy.contains(w.outcomes.confirmed).should('be.visible');
    // The write's receipt.
    cy.contains('section', w.requestId('w-3')).should('be.visible');
    askedAsAKey();
  });
});

/** Approve `id` through the front door with no security key's answer: refused, nothing handed over. */
function unsignedApproval(id: string) {
  cy.task('token').then((token) => {
    const auth = { Authorization: `Bearer ${String(token)}` };
    const policy = '5eed000000000000000000000000000000000000000000000000000000000001';
    const approve = { resource: 'write', candidate: { id, digest: policy }, change: { change: 'approve', id } };
    cy.request({ method: 'POST', url: '/v1/writes/review', headers: auth, body: approve }).then((review) => {
      const body: unknown = review.body;
      const digest = typeof body === 'object' && body !== null && 'value' in body && typeof body.value === 'object' && body.value !== null && 'digest' in body.value ? String(body.value.digest) : '';
      cy.request({ method: 'POST', url: '/v1/writes/apply', headers: auth, body: { digest, approvals: [] }, failOnStatusCode: false }).then((applied) => {
        expect(applied.status).to.be.within(400, 499);
        expect(JSON.stringify(applied.body)).to.contain('signature_needed');
      });
    });
  });
}
