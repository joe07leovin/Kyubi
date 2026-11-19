// The six goal steps of the first slice, in a browser, on the real engine. Run on a freshly
// prepared folder (tools/first-slice/prepare.py) while `kyubi run` is running.

function logIn(path = '/') {
  cy.visit(path);
  cy.task('token').then((value) => {
    if (typeof value !== 'string' || value === '') {
      throw new Error('set KYUBI_FRONT_DOOR_TOKEN to the token kyubi run was started with');
    }
    cy.findLabel('Front door token').type(value, { log: false });
  });
  cy.contains('button', 'Log in').click();
  cy.get('nav[aria-label="Main"]').should('be.visible');
  if (path.includes('/sources')) { cy.get('button[aria-label="Readings from press-line"]').click(); }
}

Cypress.Commands.add('findLabel', (text: string) => cy.contains('label', text).invoke('attr', 'for').then((id) => cy.get(`#${String(id)}`)));

declare global {
  // eslint-disable-next-line @typescript-eslint/no-namespace
  namespace Cypress {
    interface Chainable {
      findLabel(text: string): Chainable<JQuery>;
    }
  }
}

describe('first slice on the Mitsubishi memory simulator', () => {
  it('refuses a wrong token and makes no request outside Kyubi', () => {
    cy.intercept({ url: /^(?!http:\/\/127\.0\.0\.1)/ }, () => {
      throw new Error('a request left Kyubi');
    });
    cy.visit('/');
    cy.findLabel('Front door token').type('not-the-token');
    cy.contains('button', 'Log in').click();
    cy.contains('That token was not accepted').should('be.visible');
  });

  it('1. shows each source and that it is reading', () => {
    logIn('/#/sources');
    cy.contains('tr', 'press-line').within(() => {
      cy.contains('Reading');
    });
  });

  it('2. shows the latest readings, and the unmapped ones by their own name', () => {
    logIn('/#/sources');
    cy.contains('tr', 'press-line D:100').within(() => {
      cy.contains('Not mapped yet');
      cy.contains('No quality from source');
    });
    cy.contains('1–4 of 4');
    cy.contains('tr', 'press-line D:100').contains('ago');
  });

  it('3. shows the plant tree from the mapping, with what is not in it', () => {
    logIn('/#/model');
    cy.contains('section', 'Plant').within(() => {
      cy.contains('Not in the plant: 4 not sure, 0 answered No, 0 not in the mapping.');
    });
  });

  it('4. shows the tags Kyubi is not sure of, each with its guess, confidence and reason', () => {
    logIn('/#/model');
    cy.contains('button', 'Needs naming').click();
    cy.contains('button', 'Review one by one').click();
    cy.contains('article[aria-label="D:100"]', 'D:100').within(() => {
      cy.contains('Signal: d-100');
      cy.contains('Low');
      cy.contains('No known pattern matched');
      cy.contains('button', 'Confirm this and 2 like it');
    });
  });

  it('5. confirms look-alikes together and corrects one tag, recorded as an import is', () => {
    logIn('/#/model');
    cy.contains('button', 'Needs naming').click();
    cy.contains('article', 'D:100').contains('button', 'Confirm this and 2 like it').click();
    cy.get('[role="dialog"]').contains('button', 'Confirm').click();
    cy.contains('Recorded in the mapping history.');
    cy.contains('article', 'M:7').contains('button', 'Correct').click();
    cy.contains('article', 'M:7').within(() => {
      cy.findLabel('Signal').clear().type('door-closed');
      cy.contains('button', 'Confirm with these values').click();
    });
    cy.get('[role="dialog"]').contains('button', 'Confirm').click();
    cy.contains('Kyubi is sure of every tag it has seen.');
  });

  it('6. shows each reading under its meaning after confirming', () => {
    logIn('/#/sources');
    cy.contains('tr', 'press-line D:100').contains('demo-company/demo-site/press-hall/line-1/press-1/d-100');
    cy.contains('tr', 'press-line M:7').contains('door-closed');
    cy.visit('/#/model');
    cy.contains('demo-company');
  });

  it('says Kyubi is not answering when it is stopped, and shows no old value as live', () => {
    // Last: it stops Kyubi with the command in KYUBI_STOP_COMMAND.
    cy.task('canStopKyubi').should('equal', true);
    logIn('/#/sources');
    cy.contains('press-line D:100');
    cy.task('stopKyubi');
    cy.contains('Kyubi is not answering');
    cy.contains('press-line D:100').should('not.exist');
  });
});

export {};
