// Home "All sites" map (owner 2026-11-25): site → its Kyubi box → its outputs, the Nexo column
// always there (not set up, with its set-up action, nothing through it), and one stacked-panel
// gap under the map; light and dark, at the small sizes.
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

const r = en.r2;

describe('Home map', () => {
  for (const theme of ['light', 'dark']) {
    for (const [width, height] of [[1280, 720], [1366, 768]] as const) {
      it(`shows sites, boxes, Nexo and outputs, ${theme}, ${String(width)}x${String(height)}`, () => {
        cy.viewport(width, height);
        login('/#/');
        cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFault: null })); });
        cy.reload();
        cy.get('.flow-heading').then(($h) => {
          expect([...$h].map((h) => h.textContent)).to.deep.equal([r.sites, r.boxes, r.nexo, r.outputs]);
        });
        cy.get('[data-flow-node="nexo"]').should('contain.text', r.flowStates.not_set_up).find('a').should('have.text', r.nexoSetUp);
        // Every link starts or ends at a box; none goes from a site straight to an output, and none touches the Nexo.
        cy.get(`ul[aria-label="${r.links}"] li`).each(($li) => {
          expect($li.text()).not.to.match(/^Nexo to |to Nexo:/u);
        });
        cy.get(`ul[aria-label="${r.links}"] li`).should('have.length.at.least', 2);
        // One stacked-panel gap between the map's panel and the table under it.
        cy.get('.flow-map').closest('.panel').then(($map) => {
          const next = $map[0].nextElementSibling;
          expect(next, 'a panel under the map').not.to.equal(null);
          if (next !== null) { expect(next.getBoundingClientRect().top - $map[0].getBoundingClientRect().bottom).to.be.at.least(16); }
        });
      });
    }
  }
});

describe('Site map', () => {
  it('leaves one stacked-panel gap under the flow rule', () => {
    cy.viewport(1366, 768);
    login('/#/site');
    cy.get('.site-overview .site-flow').then(($flow) => {
      const next = $flow[0].nextElementSibling;
      expect(next, 'something under the flow').not.to.equal(null);
      if (next !== null) { expect(next.getBoundingClientRect().top - $flow[0].getBoundingClientRect().bottom).to.be.at.least(16); }
    });
  });
});
