// Log in and out with the front door token, in a browser, on the real engine (`kyubi run` with
// KYUBI_FRONT_DOOR_TOKEN set). The home screen '#/' is where a log-in lands.

function token(): Cypress.Chainable<string> {
  return cy.task('token').then((value) => {
    if (typeof value !== 'string' || value === '') {
      throw new Error('set KYUBI_FRONT_DOOR_TOKEN to the token kyubi run was started with');
    }
    return value;
  });
}

describe('log in', () => {
  it('refuses a wrong token and says so, without logging in', () => {
    cy.visit('/#/');
    cy.contains('label', 'Front door token').click();
    cy.focused().type('not-the-token');
    cy.contains('button', 'Sign in').click();
    cy.contains('That token was not accepted').should('be.visible');
    cy.get('nav[aria-label="Main"]').should('not.exist');
  });

  it('logs in to the home screen, and Sign out in Settings goes back to the log-in page', () => {
    cy.visit('/#/');
    token().then((value) => {
      cy.contains('label', 'Front door token').click();
      cy.focused().type(value, { log: false });
    });
    cy.contains('button', 'Sign in').click();
    cy.get('nav[aria-label="Main"]').should('be.visible');
    cy.location('hash').should('eq', '#/');
    cy.visit('/#/settings');
    cy.contains('button', 'Sign out').click();
    cy.contains('h1', 'Sign in to Kyubi').should('be.visible');
  });
  it('logs in with a token the browser filled in (no typing, no input event)', () => {
    cy.visit('/#/');
    token().then((value) => {
      cy.contains('label', 'Front door token').invoke('attr', 'for').then((id) => {
        cy.get(`[id="${String(id)}"]`).then(($field) => {
          const field = $field.get(0);
          // The field lives in the application's window: its own HTMLInputElement, not the spec's.
          const Input = field?.ownerDocument.defaultView?.HTMLInputElement;
          if (field === undefined || Input === undefined || !(field instanceof Input)) { throw new Error('the token is not a field'); }
          // As autofill: the value set by the browser, then its autofill animation starts.
          field.value = value;
          field.dispatchEvent(new Event('animationstart', { bubbles: true }));
        });
      });
    });
    cy.contains('button', 'Sign in').should('not.be.disabled').click();
    cy.get('nav[aria-label="Main"]').should('be.visible');
  });
});
