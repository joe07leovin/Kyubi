// The first run on the real engine, nothing stubbed: the one-time code from the file the engine
// wrote, the admin, the recovery key shown at once and the SAME key after a reload and signing in
// again (the engine keeps one until finish), and Next only once it is stored.
import { WALK, act, type World } from '../real/play';

describe('first run, on the real engine', () => {
  it('makes the admin, shows one recovery key that a reload keeps, and needs it stored', () => {
    cy.task<World>('freshWorld', null, { timeout: 180000 }).then((world) => {
      const [admin] = WALK;
      admin.act.forEach((a) => { act(world, a); });
      cy.contains('h1', 'Save your recovery key').should('be.visible');
      cy.contains(/[0-9A-Z]{4}(-[0-9A-Z]{4}){4}/).invoke('text').then((shown: string) => {
        const key = /[0-9A-Z]{4}(-[0-9A-Z]{4}){4}/.exec(shown)?.[0] ?? '';
        expect(key).to.not.equal('');
        cy.reload();
        // A reload asks the admin to sign in again; the key shown then is the same one.
        cy.contains('Sign in to finish set-up').should('be.visible');
        cy.contains('label', /^\s*Name\s*$/).click();
        cy.focused().type('Example Admin');
        cy.contains('label', /^\s*Password\s*$/).click();
        cy.focused().type('example correct horse battery', { log: false });
        cy.contains('button', 'Sign in').click();
        cy.contains(key).should('be.visible');
      });
      cy.contains('button', 'Next').should('be.disabled');
      cy.contains('label', 'I have stored it somewhere safe').click();
      cy.contains('button', 'Next').click();
      cy.contains('Set up your first site').should('be.visible');
    });
  });
});
