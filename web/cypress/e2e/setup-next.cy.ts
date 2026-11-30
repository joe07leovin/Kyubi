// Set-up (owner 2026-11-23): a Next that saves saves AND goes on in one click; buttons never look
// like fields (three button roles, one field style); every field has the token padding.
import { en } from '../../src/strings/en';
import { KNOWN_SITE, knownDraft, login, toSources } from '../support/disposable';

const t = en.setup;

describe('set-up', () => {
  // A known set-up draft, whatever another spec left in the same engine (never spec order).
  before(() => { knownDraft(); });
  it('saves the site name and opens Schema in one click', () => {
    login('/#/setup?step=name');
    cy.get('#site-name').clear();
    cy.get('#site-name').type(KNOWN_SITE);
    cy.contains('button', t.nextTo(t.step.schema)).click();
    cy.location('hash').should('contain', 'step=schema');
  });

  it('never draws a button like a field, and pads every field the same', () => {
    toSources();
    cy.get('.adapter-grid .pkg-act').first().within(() => { cy.contains('button', en.catalogue.add).click(); });
    cy.get('.adapter-grid .pkg-open').should('be.visible');
    cy.viewport(1280, 720);
    cy.get('.adapter-grid .pkg-open').scrollIntoView();
    cy.wait(300);
    cy.screenshot('source-form-1280x720', { capture: 'viewport', overwrite: true });
    cy.document().then((doc) => {
      const win = doc.defaultView;
      if (win === null) { throw new Error('no window'); }
      const look = (el: Element) => { const s = win.getComputedStyle(el); return `${s.backgroundColor}|${s.borderTopColor}|${s.borderTopStyle}`; };
      const visible = (el: Element) => el.getClientRects().length > 0;
      const fields = Array.from(doc.querySelectorAll('main input:not([type="checkbox"]):not([type="radio"]):not(.sr-only), main select, main textarea')).filter(visible);
      const buttons = Array.from(doc.querySelectorAll('main .btn, main .btn-2')).filter(visible);
      expect(fields.length, 'fields on the page').to.be.greaterThan(2);
      expect(buttons.length, 'buttons on the page').to.be.greaterThan(1);
      const fieldLooks = new Set(fields.map(look));
      for (const button of buttons) {
        expect(fieldLooks.has(look(button)), `${button.textContent} looks like a field`).to.equal(false);
      }
      for (const field of fields) {
        const s = win.getComputedStyle(field);
        expect(`${s.paddingTop} ${s.paddingRight}`, field.id).to.equal('8px 12px');
      }
    });
  });

  it('ends a change that never answers at the deadline, in plain words, and reads the draft again (UX-02)', () => {
    login('/#/setup?step=name');
    // The apply never answers.
    cy.intercept('POST', '/v1/set-up/apply', () => new Promise<never>(() => undefined));
    cy.intercept('POST', '/v1/look').as('look');
    cy.get('#site-name').clear();
    cy.get('#site-name').type('Porto Plant');
    cy.contains('button', t.nextTo(t.step.schema)).click();
    // The disposable engine's change deadline is 10 s (config/front-door-fake.toml).
    cy.contains(en.refused.timeout, { timeout: 20_000 }).should('be.visible');
    cy.wait('@look');
  });
});
