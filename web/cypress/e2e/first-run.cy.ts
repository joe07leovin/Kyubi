// The first-run wizard, in a browser. The engine's first-run answers are stubbed, so this runs
// against any box: a box already set up would otherwise never show the wizard.

const KEY = 'K7QF-2M9X-VR4D-8HTL-PW3C';

describe('first run', () => {
  it('makes the admin, makes the recovery key once on a click, and needs it stored to go on', () => {
    let issued = 0;
    cy.intercept('GET', '/v1/first-run', { statusCode: 200, body: { step: 'admin', code_required: true } });
    cy.intercept('POST', '/v1/first-run/admin', { statusCode: 200, body: { token: 'session-token', name: 'Anna' } });
    cy.intercept('POST', '/v1/first-run/recovery', (request) => { issued += 1; request.reply({ statusCode: 200, body: { key: KEY } }); });
    cy.intercept('GET', '/v1/first-run/plugins', { statusCode: 200, body: { plugins: [] } });
    cy.visit('/#/');
    cy.contains('h1', 'Make the first admin').should('be.visible');
    cy.contains('label', 'One-time code').click();
    cy.focused().type('4821-7736');
    cy.contains('label', 'Your name').click();
    cy.focused().type('Anna');
    cy.contains('label', 'Password').click();
    cy.focused().type('correct horse battery', { log: false });
    cy.contains('button', 'Next').click();
    cy.contains('h1', 'Save your recovery key').should('be.visible');
    // Nothing is issued until the person asks.
    cy.wrap(null).then(() => { expect(issued).to.eq(0); });
    cy.contains('button', 'Make the recovery key').click();
    cy.contains(KEY).should('be.visible');
    cy.wrap(null).then(() => { expect(issued).to.eq(1); });
    cy.contains('button', 'Next').should('be.disabled');
    cy.contains('label', 'I have stored it somewhere safe').click();
    cy.contains('button', 'Next').click();
    cy.contains('h1', 'Choose what to connect').should('be.visible');
    cy.wrap(null).then(() => { expect(issued).to.eq(1); });
  });
});
