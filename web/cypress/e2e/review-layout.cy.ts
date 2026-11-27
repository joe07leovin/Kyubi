// Whole-window Review 3 evidence on the disposable engine and locally served reference.
import { manyUnsure } from '../../src/test/samples';
import { en } from '../../src/strings/en';
import { login, reviewClock } from '../support/disposable';

beforeEach(() => { cy.viewport(1440, 1000); reviewClock(); });

describe('Review 3', () => {
  // First: the simulator's Sure names are still there (later tests confirm them).
  it('accepts the Sure names in one step, previewed, with the past fixed from a chosen time', () => {
    const g = en.model.groups;
    login('/#/model?tab=naming');
    cy.get('main select').filter(':visible').last().select('drawing');
    cy.contains('h3', /^Sure · /);
    cy.get('section[aria-labelledby="names-sure"] li').should('have.length.at.least', 1);
    cy.contains('summary', g.historyOptions).click();
    cy.contains('label', g.fixPast).find('input').check();
    cy.get(`input[aria-label="${g.fixPastFrom}"]`).type('2020-03-04T05:06');
    cy.contains('button', /^Accept all /).click();
    cy.get('[role="dialog"]').should('contain.text', 'correction from').contains('button', en.model.confirm).click();
    cy.contains(en.model.done);
    cy.contains('h3', /^Sure · /).should('not.exist');
  });
  it('confirms a simulator group through the existing reviewed change path', () => {
    login('/#/model/naming');
    cy.get("main select").filter(':visible').last().select('drawing');
    cy.get('tbody tr').last().contains('button', en.model.correct).click();
    cy.contains('button', /Confirm this and/).click();
    cy.get('[role="dialog"]').contains('button', en.model.confirm).click();
    cy.contains(en.model.done);
    cy.contains('button', en.model.tabs.plant).click();
    cy.get('button[aria-label="Select press-1"]').click();
    cy.contains('td', '°C');
    cy.contains('p', 'press must have temperature');
    cy.get('.machine-select').should('have.length', 1);
    cy.reload();
    cy.contains('td', '°C');
  });
  for (const theme of ['light', 'dark']) {
    for (const screen of ['home', 'site', 'model']) {
      it(`built ${screen}, ${theme}`, () => {
        login(screen === 'home' ? '/#/' : `/#/${screen}`);
        if (theme === 'dark') { cy.get('nav a[href="#/settings"]').click(); cy.contains('button', en.settings.dark).click(); cy.go('back'); }
        cy.get('aside[aria-label="Ask"]').should('not.exist');
        cy.get('nav.rail a svg').first().should('have.css', 'fill', 'none');
        cy.get('main').find('.btn').should('have.length', screen === 'model' ? 0 : 1);
        if (screen === 'home') {
          cy.contains('h1', en.r2.allSites);
          cy.contains(en.r3.whatShare);
          cy.get('section[aria-label="Sites"] th').should('have.length', 4);
        } else if (screen === 'site') {
          // One box and one arrow per adapter, each with its own state.
          cy.get('.flow-end').should('have.length', 3);
          cy.get('.end-wire').should('have.length', 3);
          cy.get('.end-wire-down').should('have.length', 1);
          cy.contains('a', en.site.open('simulated-source')).click();
          cy.contains('simulated-source D:10');
        } else {
          cy.contains('button', en.r2.addDrawing).should('not.exist');
          cy.get('button[aria-label="Select press-1"]').click();
          cy.contains('td', '°C');
          cy.contains('a', en.r3.leaves);
          cy.get('section[aria-label="Relations"]').then((relations) => cy.get('section[aria-label="Context"]').then((context) => { expect(relations[0].getBoundingClientRect().top).to.equal(context[0].getBoundingClientRect().top); }));
        }
        cy.document().then(async (doc) => {
          await doc.fonts.ready;
          expect(doc.documentElement.scrollWidth).to.be.at.most(doc.documentElement.clientWidth);
          const height = doc.querySelector('.band')?.getBoundingClientRect().height;
          return height;
        }).then((height) => cy.task('log', `MEASURE built ${screen} ${theme} banner=${String(height)}px`));
        cy.scrollTo('top', { ensureScrollable: false });
        cy.screenshot(`review3-${screen}-${theme}`, { capture: 'viewport' });
        if (screen === 'home') {
          cy.get('.band').screenshot(`review3-banner-${theme}`);
          cy.contains('.top-bar button', en.ask).click();
          cy.get('aside[aria-label="Ask"]').should('be.visible');
          cy.scrollTo('top', { ensureScrollable: false });
          cy.screenshot(`review3-ask-${theme}`, { capture: 'viewport' });
        }
      });
    }
  }
  it('pages 2,000 naming suggestions within the unchanged one-second bound', () => {
    const total = 2000;
    const page = 100;
    const budget = 1000;
    const reply = manyUnsure(total);
    cy.intercept('POST', '/v1/look', (request) => {
      const body: unknown = request.body;
      if (typeof body === 'object' && body !== null && 'operation' in body && body.operation === 'unsure') {
        const answer = reply({ ...body });
        request.reply({ statusCode: answer.status, body: answer.body });
      }
    });
    login('/#/model/naming');
    cy.contains('td .mono', 'TT0000');
    const turns: number[] = [];
    for (let index = 1; index < total / page; index += 1) {
      let started = 0;
      cy.then(() => { started = performance.now(); });
      cy.contains('button', en.pager.next).click();
      cy.contains('td .mono', `TT${String(index * page).padStart(4, '0')}`);
      cy.then(() => {
        const elapsed = performance.now() - started;
        turns.push(elapsed);
        expect(elapsed).to.be.lessThan(budget);
      });
      cy.get('tbody tr:not(.group-row)').should('have.length', page);
    }
    cy.then(() => cy.task('log', `2,000 browser tags: ${String(turns.length)} turns, mean ${String(Math.round(turns.reduce((sum, value) => sum + value, 0) / turns.length))} ms, slowest ${String(Math.round(Math.max(...turns)))} ms`));
  });

});

for (const theme of ['light', 'dark']) {
  for (const screen of ['home', 'sources', 'model']) {
    it(`v26 reference: ${screen}, ${theme}`, () => {
      cy.intercept({ url: /^https:\/\// }, { statusCode: 204 });
      cy.task('referenceUrl').then((reference) => {
        if (typeof reference !== 'string' || reference === '') { throw new Error('local reference address missing'); }
        cy.visit(`${reference}/kyubi-ui-v26.html#${screen}`, { onBeforeLoad(win) { win.localStorage.clear(); } });
      });
      cy.document().then((doc) => new Promise<void>((resolve, reject) => { const fonts = doc.createElement('link'); fonts.rel = 'stylesheet'; fonts.href = '/fonts.css'; fonts.onload = () => { resolve(); }; fonts.onerror = () => { reject(new Error('local reference fonts missing')); }; doc.head.append(fonts); }));
      cy.get('button.rail-ask').then((button) => { if (button.attr('aria-pressed') === 'true') { cy.wrap(button).click(); } });
      if (theme === 'dark') { cy.get('[data-theme-toggle]:visible').click(); }
      cy.document().then(async (doc) => {
        await doc.fonts.load('300 32px Jost');
        await doc.fonts.ready;
        const height = doc.querySelector('[data-fault-band]:not([hidden])')?.getBoundingClientRect().height;
        return height;
      }).then((height) => cy.task('log', `MEASURE v26 ${screen} ${theme} banner=${String(height)}px`));
      cy.screenshot(`review3-v26-${screen}-${theme}`, { capture: 'viewport' });
    });
  }
}
