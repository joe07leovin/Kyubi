import { en } from '../../src/strings/en';

export function login(path: string) {
  cy.visit(path, { onBeforeLoad(win) { win.localStorage.clear(); win.sessionStorage.clear(); } });
  cy.task('token').then((token) => {
    if (typeof token !== 'string' || token === '') { throw new Error('disposable token missing'); }
    cy.get('input').type(token, { log: false });
  });
  cy.contains('button', en.login.submit).click();
  cy.get('nav[aria-label="Main"]').should('be.visible');
  // The disposable engine has a stopped source: its fault band shows once the views are in. Set-up
  // pages show their step band instead (no fault banner during set-up, owner 2026-11-23).
  cy.get('.band[data-tone="fault"], .step-page, .step-band').should('be.visible');
}

export function reviewClock() {
  cy.task('fakeTime').then((at) => {
    if (typeof at !== 'number' || !Number.isFinite(at)) { throw new Error('fixture clock missing'); }
    cy.clock(at, ['Date']);
  });
}
