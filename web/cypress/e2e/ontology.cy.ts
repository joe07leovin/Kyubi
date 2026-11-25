// Model › Ontology on the fake front door (docs/designs/v27/types.html): the definitions as a
// graph with a kind's rules beside it, and the knowledge graph checked against them. A
// violation appears, is decided in Decisions (kept as an exception, or fixed), and clears. The
// built pictures are kept beside the designs at the two small screens, light and dark.
import { en } from '../../src/strings/en';
import { at, login } from '../support/disposable';

const t = en.model.onto;
const d = en.decisions;
const b = en.breaks;
const SIZES = [[1280, 720], [1366, 768]] as const;
const THEMES = ['light', 'dark'] as const;

function theme(name: (typeof THEMES)[number]) {
  cy.window().then((win) => {
    win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme: name, askOpen: false, dismissedFault: null }));
  });
  cy.reload();
  cy.get('html').should('have.attr', 'data-theme', name);
}

function fits() {
  cy.document().then((doc) => {
    expect(doc.documentElement.scrollWidth, 'no sideways page scroll').to.be.at.most(doc.documentElement.clientWidth);
    expect(doc.querySelectorAll('main [data-primary]:not(:disabled)').length).to.be.at.most(1);
  });
}

describe('Model › Ontology', () => {
  it('opens from the Model tabs, selects a kind and shows its rules, then the knowledge graph with its relations', () => {
    login('/#/model');
    cy.contains('button', en.model.tabs.ontology).click();
    cy.get('svg[aria-label="' + t.definitionsGraph + '"]').should('be.visible');
    cy.contains('p', t.selectKind).should('be.visible');
    // A kind with a machine, from the fake pack: its rules with units, its machine, the pack.
    cy.get('[role="button"][aria-label^="' + t.kind(1) + ' press"]').click();
    cy.contains('h4', t.effects.must).should('be.visible');
    cy.contains('li', 'temperature').should('contain.text', '°C');
    cy.contains('h4', t.effects.must_not).next().should('contain.text', 'level');
    cy.contains('a', 'press-1').should('have.attr', 'href', '#/model?tab=plant&node=machine');
    cy.contains('li', t.actsOnWords('feeds', 'fed by')).should('be.visible');
    cy.location('hash').should('contain', 'kind=press');
    // Keyboard: a box is reached with Tab and chosen with Enter.
    cy.get('[role="button"][aria-label^="' + t.kind(0) + ' pump"]').focus().type('{enter}');
    cy.location('hash').should('contain', 'kind=pump');
    // A relation between kinds, from the pack: in the panel with its pack, and as a typed line.
    cy.contains('h4', t.effects.must).next().should('contain.text', t.relationRule('feeds', 'tank')).and('contain.text', 'SIM-001');
    cy.get('svg[aria-label="' + t.definitionsGraph + '"] .ng-words').should('contain.text', t.ruleEdge('must', 'feeds'));
    // The knowledge graph: the hall holds the machines; the press's hydraulics under the press.
    cy.contains('button', t.views.knowledge).click();
    cy.get('svg[aria-label="' + t.plantGraph + '"]').should('be.visible');
    cy.get('[role="button"][aria-label*="press-1"]').click();
    cy.contains('a', t.openInPlant).should('have.attr', 'href', '#/model?tab=plant&node=machine');
    cy.contains('dd', 'hydraulics').should('be.visible');
  });

  for (const name of THEMES) {
    it(`keeps the built pictures beside the design, ${name}`, () => {
      login('/#/model?tab=ontology&kind=press');
      theme(name);
      for (const [width, height] of SIZES) {
        cy.viewport(width, height);
        cy.visit('/#/model?tab=ontology&kind=press');
        cy.get('[role="button"][aria-pressed="true"]').should('contain.text', 'press');
        cy.contains('h4', t.effects.must).should('be.visible');
        fits();
        cy.screenshot(`types.built-${String(width)}x${String(height)}-${name}`, { capture: 'viewport', overwrite: true });
        // The feed pump feeds no tank yet: it breaks the pack's rule, red, with the rule and pack.
        cy.visit('/#/model?tab=ontology&view=knowledge&node=feed-pump');
        cy.get('.ng-box.ng-alarm').should('have.length', 1).and('contain.text', 'feed-pump');
        cy.contains('h4', t.breaks).next().should('contain.text', b.rule('pump must feeds tank', 'SIM-001'));
        fits();
        cy.screenshot(`types.built-knowledge-${String(width)}x${String(height)}-${name}`, { capture: 'viewport', overwrite: true });
        cy.visit('/#/decisions?filter=ontology');
        cy.contains('strong', d.breaksWaiting(1)).should('be.visible');
        fits();
        cy.screenshot(`decisions.built-ontology-${String(width)}x${String(height)}-${name}`, { capture: 'viewport', overwrite: true });
      }
    });
  }

  it('shows a violation, asks before a change that breaks a rule, keeps one as an exception and clears the other by fixing it', () => {
    const missing = b.line('missing_relation', 'feed-pump', 'feeds', null);
    const wrong = b.line('relation_not_allowed', 'press-1', 'feeds', 'oil-tank');
    // Proposed through the engine's own requests, as Model › a machine › Relationships sends
    // them (that form has its own walk): this walk is about deciding.
    const propose = (from: string, to: string, why: string) => {
      cy.task('token').then((token) => {
        const auth = { Authorization: `Bearer ${String(token)}` };
        cy.request({ method: 'POST', url: '/v1/look', headers: auth, body: { operation: 'link_proposals' } }).then((list) => {
          const digest = String(at(list.body, 'digest'));
          cy.request({ method: 'POST', url: '/v1/context/review', headers: auth, body: { resource: 'model', candidate: { id: 'relationships', digest }, relationship: { operation: 'propose_relationship', from, relation: 'feeds', to, why } } }).then((review) => {
            cy.request({ method: 'POST', url: '/v1/context/apply', headers: auth, body: { digest: at(review.body, 'value', 'digest'), approvals: [] } });
          });
        });
      });
    };
    login('/#/model?tab=ontology&view=knowledge');
    cy.contains('p', t.broken(1)).should('be.visible');
    cy.contains('a', t.decide).click();
    cy.contains('li', missing).should('be.visible');
    // A relation only pumps may have, proposed for the press: approving it says what it breaks.
    propose('machine', 'oil-tank', 'the drawing shows an oil line');
    cy.visit('/#/decisions?filter=relationships');
    cy.get(`button[aria-label="${d.approveOf(d.link('press-1', 'feeds', 'oil-tank'))}"]`).click();
    cy.get('[role="dialog"]').should('contain.text', b.gateTitle(1)).and('contain.text', b.rule('pump must feeds tank', 'SIM-001'));
    cy.screenshot('decisions.built-breaks-1280x720-light', { capture: 'viewport', overwrite: true });
    cy.contains('[role="dialog"] button', b.gateApply).click();
    cy.contains('p', d.linkDone).should('be.visible');
    // Applied anyway: it waits in Decisions; a person keeps it as an exception, with why.
    cy.visit('/#/decisions?filter=ontology');
    cy.contains('strong', d.breaksWaiting(2)).should('be.visible');
    cy.get(`button[aria-label="${d.keepOf(wrong)}"]`).click();
    cy.get('#keep-why').type('the press oil is filled from the tank by hand, a temporary line');
    cy.contains('[role="dialog"] button', en.model.confirm).click();
    cy.contains('p', d.keepDone).should('be.visible');
    cy.contains('strong', d.breaksWaiting(1)).should('be.visible');
    cy.contains('li', wrong).should('not.exist');
    // The other is fixed: the feed pump's relation proposed and approved; nothing asked, it clears.
    propose('feed-pump', 'oil-tank', 'the drawing shows the feed line');
    cy.visit('/#/decisions?filter=relationships');
    cy.get(`button[aria-label="${d.approveOf(d.link('feed-pump', 'feeds', 'oil-tank'))}"]`).click();
    cy.contains('p', d.linkDone).should('be.visible');
    cy.get('[role="dialog"]').should('not.exist');
    cy.visit('/#/decisions?filter=ontology');
    cy.contains('p', d.empty).should('be.visible');
    cy.visit('/#/model?tab=ontology&view=knowledge');
    cy.get('svg[aria-label="' + t.plantGraph + '"]').should('be.visible');
    cy.get('.ng-alarm').should('not.exist');
    cy.contains('p', t.broken(1)).should('not.exist');
    cy.screenshot('types.built-knowledge-cleared-1280x720-light', { capture: 'viewport', overwrite: true });
  });
});
