// Settings, in a browser, on the real engine: who is viewing, the theme, packages and Ask.

describe('settings', () => {
  beforeEach(() => {
    cy.visit('/#/settings');
    cy.task('token').then((value) => {
      if (typeof value !== 'string' || value === '') {
        throw new Error('set KYUBI_FRONT_DOOR_TOKEN to the token kyubi run was started with');
      }
      cy.contains('label', 'Front door token').click();
      cy.focused().type(value, { log: false });
    });
    cy.contains('button', 'Sign in').click();
    cy.contains('h1', 'Settings').should('be.visible');
  });

  it('shows who is viewing, the installed packages and Ask', () => {
    cy.contains('Viewing as').should('be.visible');
    cy.contains('Packages').should('be.visible');
    cy.contains('Ask').should('be.visible');
  });

  it('switches the theme and keeps it after a reload', () => {
    cy.contains('button', 'Dark').click();
    cy.get('html').should('have.attr', 'data-theme', 'dark');
    cy.reload();
    cy.get('html').should('have.attr', 'data-theme', 'dark');
    cy.contains('button', 'Light').click();
    cy.get('html').should('have.attr', 'data-theme', 'light');
  });
});
