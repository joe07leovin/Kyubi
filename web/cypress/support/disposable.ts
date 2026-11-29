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

/** The Sources step: a name and a schema first, as a person would have chosen them. */
export function toSources() {
  cy.task('token').then((token) => {
    const auth = { Authorization: `Bearer ${String(token)}` };
    // The disposable engine keeps a few jobs per run: the draft is seeded once.
    cy.request({ method: 'POST', url: '/v1/look', headers: auth, body: { operation: 'setup_draft' } }).then((draft) => {
      if (at(draft.body, 'draft', 'schema') !== null) { return; }
      cy.request({ method: 'POST', url: '/v1/look', headers: auth, body: { operation: 'setup_choices' } }).then((choices) => {
        draftEdit({ edit: 'site_name', name: 'Cork packaging' });
        draftEdit({ edit: 'schema', pack: String(at(choices.body, 'schemas', 0, 'id')) });
      });
    });
  });
  login('/#/setup?step=sources');
}
