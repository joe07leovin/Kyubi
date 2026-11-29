import { en } from '../../src/strings/en';

export function login(path: string) {
  // A new session every time: a visit that only changes the part after '#' does not load the page
  // again, so a second sign-in in one test would find the signed-in screen, not the sign-in form.
  cy.clearAllLocalStorage();
  cy.clearAllSessionStorage();
  cy.visit(path, { onBeforeLoad(win) { win.localStorage.clear(); win.sessionStorage.clear(); } });
  cy.reload();
  cy.task('token').then((token) => {
    if (typeof token !== 'string' || token === '') { throw new Error('disposable token missing'); }
    cy.get('input').type(token, { log: false });
  });
  cy.contains('button', en.login.submit).click();
  cy.get('nav[aria-label="Main"]').should('be.visible');
  // Signed in once the screen itself is drawn: its title, or a set-up step. (A fault band is not
  // waited for: a person may have dismissed it, and set-up pages show their step band instead.)
  cy.get('main#view h1, main#view .step-page').should('be.visible');
}

export function reviewClock() {
  cy.task('fakeTime').then((at) => {
    if (typeof at !== 'number' || !Number.isFinite(at)) { throw new Error('fixture clock missing'); }
    cy.clock(at, ['Date']);
  });
}

/** The value at `keys` in a JSON answer, or undefined. */
export function at(value: unknown, ...keys: readonly (string | number)[]): unknown {
  let here = value;
  for (const key of keys) {
    if (typeof here !== 'object' || here === null) { return undefined; }
    here = Object.entries(here).find(([k]) => k === String(key))?.[1];
  }
  return here;
}

/** One set-up edit through the front door, as the screens make it (review, then apply). */
function draftEdit(edit: Record<string, unknown>) {
  cy.task('token').then((token) => {
    const auth = { Authorization: `Bearer ${String(token)}` };
    cy.request({ method: 'POST', url: '/v1/look', headers: auth, body: { operation: 'setup_draft' } }).then((draft) => {
      const view = String(at(draft.body, 'view'));
      cy.request({ method: 'POST', url: '/v1/set-up/review', headers: auth, body: { resource: 'draft', candidate: { id: 'setup-draft', digest: view }, edit } }).then((review) => {
        const digest = String(at(review.body, 'value', 'digest'));
        cy.request({ method: 'POST', url: '/v1/set-up/apply', headers: auth, body: { digest, approvals: [] } });
      });
    });
  });
}

/** Confirm one tag's place through the engine's own mapping review and apply, as the screens do:
 * the engine starts every spec with nothing confirmed, so a spec that needs a machine in the plant
 * confirms its tag itself (never relying on what another spec left). A tag already confirmed (a
 * before hook runs again when Cypress reloads the spec for another origin) is left as it is. */
export function confirmTag(tag: { readonly device: string; readonly address: string }) {
  cy.task('token').then((token) => {
    const auth = { Authorization: `Bearer ${String(token)}` };
    // The engine's own address: a spec may have visited another page (the local reference) first.
    const engine = String(Cypress.config('baseUrl'));
    cy.request({ method: 'POST', url: `${engine}/v1/look`, headers: auth, body: { operation: 'unsure', after: null, limit: 100 } }).then((unsure) => {
      const page = at(unsure.body, 'page', 'items');
      const items: readonly unknown[] = Array.isArray(page) ? page : [];
      const waiting = items.some((item) => at(item, 'tag', 'device') === tag.device && at(item, 'tag', 'address') === tag.address);
      if (!waiting) { return; }
      const view = String(at(unsure.body, 'view'));
      cy.request({ method: 'POST', url: `${engine}/v1/context/review`, headers: auth, body: { resource: 'mapping', candidate: { id: 'mapping', digest: view }, edit: { edit: 'confirm', tag, evidence: 'drawing' } } }).then((review) => {
        const digest = String(at(review.body, 'value', 'digest'));
        cy.request({ method: 'POST', url: `${engine}/v1/context/apply`, headers: auth, body: { digest, approvals: [] } });
      });
    });
  });
}

/** The set-up draft every spec starts from, whatever ran before it in the same engine: the site
 * named and the first offered schema chosen, through the engine's own set-up edits. Only a part
 * that differs is changed (the disposable engine keeps a few jobs per run). */
export const KNOWN_SITE = 'Cork packaging';
export function knownDraft() {
  cy.task('token').then((token) => {
    const auth = { Authorization: `Bearer ${String(token)}` };
    cy.request({ method: 'POST', url: '/v1/look', headers: auth, body: { operation: 'setup_draft' } }).then((draft) => {
      cy.request({ method: 'POST', url: '/v1/look', headers: auth, body: { operation: 'setup_choices' } }).then((choices) => {
        const schema = String(at(choices.body, 'schemas', 0, 'id'));
        if (at(draft.body, 'draft', 'site_name') !== KNOWN_SITE) { draftEdit({ edit: 'site_name', name: KNOWN_SITE }); }
        if (at(draft.body, 'draft', 'schema') !== schema) { draftEdit({ edit: 'schema', pack: schema }); }
      });
    });
  });
}

/** The Sources step: a name and a schema first, as a person would have chosen them. */
export function toSources() {
  knownDraft();
  login('/#/setup?step=sources');
}
