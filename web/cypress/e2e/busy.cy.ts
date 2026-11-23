// A button that starts work is busy until the work ends: disabled, its label kept, a small dial
// beside it, so a second click sends nothing (owner: "I had to click Next twice").

describe('busy buttons', () => {
  it('Next on the first run sends one request however often it is clicked while it waits', () => {
    let sent = 0;
    cy.intercept('GET', '/v1/first-run', { statusCode: 200, body: { step: 'admin', code_required: true } });
    cy.intercept('POST', '/v1/first-run/admin', (request) => {
      sent += 1;
      request.reply({ delay: 1500, statusCode: 200, body: { token: 'session-token', name: 'Anna' } });
    });
    cy.visit('/#/');
    cy.contains('label', 'One-time code').click();
    cy.focused().type('4821-7736');
    cy.contains('label', 'Your name').click();
    cy.focused().type('Anna');
    cy.contains('label', 'Password').click();
    cy.focused().type('correct horse battery', { log: false });
    cy.contains('button', 'Next').click();
    cy.contains('button', 'Next').should('be.disabled').and('have.attr', 'aria-busy', 'true');
    cy.contains('button', 'Next').find('.busy-dial').should('exist');
    cy.contains('button', 'Next').click({ force: true });
    cy.wrap(null).then(() => { expect(sent).to.eq(1); });
  });
});
