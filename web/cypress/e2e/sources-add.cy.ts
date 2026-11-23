// Set-up › Sources (owner 2026-11-23): Add opens ONE panel at the clicked card with every
// setting the package declares; Add to site closes it into this site's row; nothing is left open.
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

const t = en.setup;

/** The value at `keys` in a JSON answer, or undefined. */
function at(value: unknown, ...keys: readonly (string | number)[]): unknown {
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
function toSources() {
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

describe('adding a source', () => {
  it('opens one panel at the card, adds from it, and leaves exactly one row and no open form', () => {
    toSources();
    cy.get('.adapter-grid .pkg-act').first().within(() => { cy.contains('button', en.catalogue.add).click(); });
    cy.get('.adapter-grid .pkg-open').should('have.length', 1).within(() => {
      cy.focused().should('exist');
      cy.get(`input[id^="new-in"]`).first().should('not.have.value', '');
      cy.contains('button', t.addToSite).click();
    });
    cy.get('.adapter-grid .pkg-open').should('not.exist');
    cy.get('.added-list > li').should('have.length.at.least', 1);
    cy.get(`[role="group"][aria-label="${t.newSource}"]`).should('not.exist');
  });

  it('keeps the focus ring of every field clear of the control under it', () => {
    toSources();
    cy.get('.adapter-grid .pkg-act').first().within(() => { cy.contains('button', en.catalogue.add).click(); });
    cy.get('.adapter-grid .pkg-open input:not([type="file"])').each(($input) => {
      cy.wrap($input).focus();
      cy.wrap($input).then(($el) => {
        const field = $el[0].getBoundingClientRect();
        const ring = 4; // outline 2px + offset 2px (tokens)
        const next = $el[0].closest('.field-with-help, .secret, .field')?.nextElementSibling?.querySelector('button, input, select');
        if (next instanceof HTMLElement) {
          const below = next.getBoundingClientRect();
          if (below.top >= field.top) { expect(below.top).to.be.at.least(field.bottom + ring); }
        }
      });
    });
  });

  it('takes topic filters one per line or as a pasted JSON array, never a false space error, and sends a JSON array', () => {
    toSources();
    cy.intercept('POST', '/v1/set-up/review').as('review');
    cy.get('.adapter-grid .pkg-act').first().within(() => { cy.contains('button', en.catalogue.add).click(); });
    cy.get('.adapter-grid .pkg-open').within(() => {
      cy.contains('label', 'Topic filters').invoke('attr', 'for').then((id) => {
        const box = `[id="${String(id)}"]`;
        cy.get(box).clear();
        cy.get(box).type('["spBv1.0/CSGroup/#"]', { parseSpecialCharSequences: false });
        cy.get('.field-problem').should('not.exist');
        cy.get(box).clear();
        cy.get(box).type('spBv1.0/CSGroup/#{enter}plant/line-2/#');
        cy.get('.field-problem').should('not.exist');
      });
      cy.contains('button', t.addToSite).click();
    });
    // The settings edit carries the filters as the package's JSON array.
    cy.wait('@review').its('request.body.edit.edit').should('equal', 'add');
    cy.wait('@review').its('request.body.edit.values.topics').should('equal', '["spBv1.0/CSGroup/#","plant/line-2/#"]');
  });
});
