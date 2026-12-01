// The Set password page, in a browser, as a person opens a reset link. The redeem call is
// answered by the spec (the real route is tested in Rust, with the real service); the page, the
// address bar and the history are the browser's own.
// Run: python3 tools/first-slice/check_web.py --spec cypress/e2e/set-password.cy.ts
import { en } from '../../src/strings/en';

const t = en.setPassword;
const CODE = 'K7QF-2M9X-TR4C-8HJW';
const PASSWORD = 'a brand new password';

describe('set password', () => {
  it('opens from the link, takes the code out of the address, sets the password and goes Home', () => {
    cy.intercept('POST', '/v1/people/redeem', (request) => {
      expect(request.body).to.deep.equal({ code: CODE, password: PASSWORD });
      request.reply({ token: 'set-password-session', name: 'Anna' });
    }).as('redeem');
    cy.visit(`/#/set-password/${CODE}`);
    cy.contains('h1', t.title).should('be.visible');
    // The code is gone from the address bar as the page opens, and so from the history entry.
    cy.location('hash').should('eq', '#/set-password');
    cy.url().should('not.contain', CODE);
    // One password field and one primary button.
    cy.get('input').should('have.length', 1);
    cy.contains('button', t.submit).should('be.disabled');
    cy.get('#set-password-new').type(PASSWORD, { log: false });
    cy.contains('button', t.show).click();
    cy.get('#set-password-new').should('have.attr', 'type', 'text');
    cy.contains('button', t.submit).should('not.be.disabled').click();
    cy.wait('@redeem');
    cy.location('hash').should('eq', '#/');
  });

  it('with no code in the address the person types it', () => {
    cy.intercept('POST', '/v1/people/redeem', (request) => {
      expect(request.body).to.deep.equal({ code: CODE, password: PASSWORD });
      request.reply({ token: 'typed-session', name: 'Anna' });
    }).as('redeem');
    cy.visit('/#/set-password');
    cy.get('#set-password-code').type(CODE);
    cy.get('#set-password-new').type(PASSWORD, { log: false });
    cy.contains('button', t.submit).click();
    cy.wait('@redeem');
    cy.location('hash').should('eq', '#/');
  });

  for (const [word, status] of [['code_expired', 410], ['code_used', 410], ['code_ended', 410]] as const) {
    it(`says ${word} in its own words and asks for a new link`, () => {
      cy.intercept('POST', '/v1/people/redeem', { statusCode: status, body: { error: word, message: word } });
      cy.visit(`/#/set-password/${CODE}`);
      cy.get('#set-password-new').type(PASSWORD, { log: false });
      cy.contains('button', t.submit).click();
      cy.get('[role="alert"]').should('have.text', t.refused(word));
      cy.contains(t.askAgain).should('be.visible');
      cy.get('#set-password-new').should('not.exist');
    });
  }

  it('keeps the form after a limit, so a later try is possible', () => {
    cy.intercept('POST', '/v1/people/redeem', { statusCode: 429, body: { error: 'too_many_codes', message: 'x' } });
    cy.visit(`/#/set-password/${CODE}`);
    cy.get('#set-password-new').type(PASSWORD, { log: false });
    cy.contains('button', t.submit).click();
    cy.get('[role="alert"]').should('have.text', t.refused('too_many_codes'));
    cy.get('#set-password-new').should('exist');
  });

  it('fits a phone: no sideways scroll', () => {
    cy.viewport(390, 844);
    cy.visit(`/#/set-password/${CODE}`);
    cy.contains('h1', t.title).should('be.visible');
    cy.document().then((doc) => { expect(doc.documentElement.scrollWidth).to.be.at.most(390); });
  });
});
