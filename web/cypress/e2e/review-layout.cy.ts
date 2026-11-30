// Whole-window Review 3 evidence on the disposable engine and locally served reference.
import contract from '../../src/api/contract.json';
import { en } from '../../src/strings/en';
import { confirmTag, login, reviewClock } from '../support/disposable';

beforeEach(() => { cy.viewport(1440, 1000); reviewClock(); });

describe('Review 3', () => {
  // The engine starts each spec with nothing confirmed: press-1 is in the plant once one of its tags is.
  before(() => { confirmTag({ device: 'simulated-source', address: 'D:101' }); });
  it('redirects saved Model Names links to Site Tags', () => {
    login('/#/model?tab=naming');
    cy.location('hash').should('equal', '#/site?tab=tags');
    cy.get('.tags-placement table').should('be.visible');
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
          // The map: each site through its Kyubi box (and the Nexo) to its outputs.
          cy.get('.flow-heading').then(($h) => { expect([...$h].map((h) => h.textContent)).to.deep.equal([en.r2.sites, en.r2.boxes, en.r2.nexo, en.r2.outputs]); });
          // The site once, on the map (no second Sites table repeating it).
          cy.get('[data-flow-node^="site:"]').should('have.length', 1);
          cy.contains('main table caption', en.r2.sites).should('not.exist');
        } else if (screen === 'site') {
          // One box and one arrow per adapter, each with its own state.
          cy.get('.flow-end').should('have.length', 3);
          cy.get('.end-wire').should('have.length', 3);
          cy.get('.end-wire-down').should('have.length', 1);
          // The worst box is selected first; picking another shows it and opens it.
          cy.contains('a', en.site.open('simulated-stopped'));
          cy.contains('.flow-end', 'simulated-source').click();
          cy.contains('a', en.site.open('simulated-source')).click();
          // Its latest readings, by device: the equipment and the signal in their own columns.
          cy.contains('.readings [role="row"]', 'D:10').should('contain.text', 'simulated-source');
        } else {
          cy.contains('button', en.r2.addDrawing).should('not.exist');
          cy.get('button[aria-label="Select press-1"]').click();
          cy.contains('td', '°C');
          cy.contains('a', en.r3.leaves);
          // Only what Kyubi has: the machine's relations, and no unbuilt Context panel beside them.
          cy.get('section[aria-label="Relations"]').should('contain.text', en.r2.partOf);
          cy.get('section[aria-label="Context"]').should('not.exist');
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
  it('pages 2,000 site tags within the one-second bound', () => {
    const total = 2000;
    const limit = 100;
    const row = contract.tag_pattern.rows.items[0];
    cy.intercept('POST', '/v1/look', (request) => {
      const query: unknown = request.body;
      if (typeof query !== 'object' || query === null || !('operation' in query) || query.operation !== 'tag_pattern') { return; }
      const offset = Number('after' in query ? query.after : 0);
      const items = Array.from({ length: limit }, (_, i) => {
        const name = 'TT' + String(offset + i).padStart(4, '0');
        return { ...row, name, tag: { ...row.tag, address: name } };
      });
      request.reply({ body: { ...contract.tag_pattern, total, waiting: total,
        rows: { items, next: offset + limit < total ? String(offset + limit) : null } } });
    });
    login('/#/site?tab=tags');
    cy.contains('.tags-placement tbody', 'TT0000');
    for (let offset = limit; offset < total; offset += limit) {
      let start = 0;
      cy.then(() => { start = performance.now(); });
      cy.contains('button', en.pager.next).click();
      cy.contains('.tags-placement tbody', 'TT' + String(offset).padStart(4, '0'));
      cy.then(() => { expect(performance.now() - start).to.be.lessThan(1000); });
    }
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
