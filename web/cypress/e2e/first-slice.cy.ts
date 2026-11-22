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
}

// An id may hold characters a CSS #id cannot (a tag address such as M:7): matched as an attribute.
// The whole label, not a part of it: "Signal" is not "Signal sort".
const whole = (text: string) => new RegExp(`^\\s*${text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\s*$`);
Cypress.Commands.add('findLabel', (text: string) => cy.contains('label', whole(text)).invoke('attr', 'for').then((id) => cy.get(`[id="${String(id)}"]`)));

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
    // Every request is looked at; only one to another origin than Kyubi's own fails the test.
    const kyubi = new URL(String(Cypress.config('baseUrl'))).origin;
    cy.intercept('**', (request) => {
      if (new URL(request.url).origin !== kyubi) {
        throw new Error(`a request left Kyubi: ${request.url}`);
      }
    });
    cy.visit('/');
    cy.findLabel('Front door token').type('not-the-token');
    cy.contains('button', 'Log in').click();
    cy.contains('That token was not accepted').should('be.visible');
  });

  it('1. shows each source and that it is reading', () => {
    logIn('/#/site');
    cy.get('ul[aria-label="Each arrow"]').contains('press-line to Kyubi: flowing');
  });

  it('2. shows the latest readings, and the unmapped ones by their own name', () => {
    logIn('/#/site?tab=in&selected=source%3Apress-line');
    cy.contains('tr', 'press-line D:100').within(() => {
      cy.contains('Not mapped yet');
      cy.contains('No quality from source');
    });
    cy.contains('1–4 of 4');
    cy.contains('tr', 'press-line D:100').contains('ago');
  });

  it('3. shows the plant tree from the mapping, with what is not in it', () => {
    logIn('/#/model');
    // As the first-slice tutorial says: nothing mapped yet, so no machine in any place.
    cy.contains('0 machines in 0 places');
    cy.contains('Nothing is mapped yet. Confirm tags in the list and they appear here.');
  });

  it('4. shows the tags Kyubi is not sure of, each with its guess, confidence and reason', () => {
    logIn('/#/model');
    cy.contains('button', 'Needs naming').click();
    cy.contains('tr', 'D:100').within(() => {
      cy.contains('Signal: d-100');
      cy.contains('Low');
      cy.contains('No known pattern matched');
      cy.contains('button', 'Correct').click();
    });
    cy.contains('button', 'Confirm this and 2 like it');
  });

  it('5. confirms look-alikes together and corrects one tag, recorded as an import is', () => {
    logIn('/#/model');
    cy.contains('button', 'Needs naming').click();
    cy.contains('tr', 'D:100').contains('button', 'Correct').click();
    cy.contains('button', 'Confirm this and 2 like it').click();
    cy.get('[role="dialog"]').contains('button', 'Confirm').click();
    cy.contains('Recorded in the mapping history.');
    cy.contains('tr', 'M:7').contains('button', 'Correct').click();
    cy.get('form.correction').within(() => {
      cy.findLabel('Signal').clear().type('door-closed');
      cy.contains('button', 'Confirm with these values').click();
    });
    cy.get('[role="dialog"]').contains('button', 'Confirm').click();
    cy.contains('Kyubi is sure of every tag it has seen.');
  });

  it('6. shows each reading under its meaning after confirming', () => {
    logIn('/#/site?tab=in&selected=source%3Apress-line');
    cy.contains('tr', 'press-line D:100').contains('demo-company/demo-site/press-hall/line-1/press-1/d-100');
    cy.contains('tr', 'press-line M:7').contains('door-closed');
    // As the first-slice tutorial says: the plant now has its machine, in its place.
    cy.visit('/#/model');
    cy.contains('1 machine in 1 place');
    cy.contains('press-1');
  });

  it('says Kyubi is not answering when it is stopped, and shows no old value as live', () => {
    // Last: it stops Kyubi with the command in KYUBI_STOP_COMMAND.
    cy.task('canStopKyubi').should('equal', true);
    logIn('/#/site?tab=in&selected=source%3Apress-line');
    cy.contains('press-line D:100');
    cy.task('stopKyubi');
    cy.contains('Kyubi is not answering');
    cy.contains('press-line D:100').should('not.exist');
  });
});

export {};
