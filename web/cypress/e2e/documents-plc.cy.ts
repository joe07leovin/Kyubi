// Model › From drawings › a PLC file on the fake front door (docs/designs/v27/documents-plc.html,
// owner approved 2026-11-25): a synthetic program opens from the list, shows its machines from
// the plant and every finding once (backup twins folded), searched and paged by the engine, and
// is filed with one action. The built pictures are kept beside the mock.
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

const t = en.documents.file;
const SIZES = [[1280, 720], [1366, 768]] as const;
const THEMES = ['light', 'dark'] as const;
const NAME = 'LINE-A-program.xml';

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

function openFile() {
  cy.get(`button[aria-label="${en.documents.openOf(NAME)}"]`).click();
  cy.contains('h3', NAME).should('be.visible');
}

describe('Model › From drawings › a PLC file', () => {
  for (const name of THEMES) {
    it(`keeps the built pictures beside the mock, ${name}`, () => {
      login('/#/model?tab=drawings');
      theme(name);
      for (const [width, height] of SIZES) {
        cy.viewport(width, height);
        cy.visit('/#/model?tab=drawings');
        openFile();
        cy.contains('td', 'press-1').should('be.visible');
        fits();
        cy.screenshot(`documents-plc.built-${String(width)}x${String(height)}-${name}`, { capture: 'viewport', overwrite: true });
      }
    });
  }

  it('opens the program, shows its machines and every finding once, searches, pages and files it', () => {
    cy.viewport(1280, 720);
    login('/#/model?tab=drawings');
    // In the list: what it is and Open, never thousands of rows.
    cy.contains('section', NAME).within(() => {
      cy.contains(en.documents.adds(5_012)).should('be.visible');
      cy.get('table').should('not.exist');
    });
    openFile();
    cy.location('hash').should('contain', 'document=');
    cy.contains(t.unfiled).should('be.visible');
    // The machines: the plant's by name, its live tags the file explains; one not in the plant.
    cy.contains('h3', t.machines(4)).should('be.visible');
    cy.contains('tr', 'press-1').should('not.contain.text', t.inPlant).and('contain.text', 'press-1/temperature').and('contain.text', t.ofTags(2, 3));
    cy.contains('tr', 'FPR_A3').should('contain.text', t.notInPlant).and('contain.text', 'FILTER, line 3');
    // Each machine's kind as Kyubi proposes it, decided in Decisions › Kinds.
    cy.contains('tr', 'press-1').should('contain.text', t.kindProposed('press', 92));
    cy.get(`a[aria-label="${t.decideKindOf('press-1')}"]`).should('have.attr', 'href', '#/decisions?filter=kinds');
    // A place in a program is a line, never a page.
    cy.get('main').invoke('text').should('not.match', /\bpage \d/u);
    // Every finding once: open the list; the copies are named beside their originals.
    cy.contains('summary', t.all(5_012)).should('contain.text', t.folded(2_511)).click();
    cy.contains('tr', 'alarmQ0').should('contain.text', t.copies(['alarmQ0Bkp'])).and('contain.text', 'ALARMS, line 400');
    cy.contains('summary', t.all(5_012)).scrollIntoView({ offset: { top: -16, left: 0 } });
    cy.screenshot('documents-plc.built-all-findings-1280x720-light', { capture: 'viewport', overwrite: true });
    // The next page, then a copy's name finds its original; the list stays open throughout.
    cy.get('nav.pager').contains('button', en.pager.next).click();
    cy.get('nav.pager').should('contain.text', en.pager.range(101, 200, 2_511));
    cy.get('#doc-file-find').type('alarmQ42Bkp');
    cy.contains('button', en.documents.find).click();
    cy.get('nav.pager').should('contain.text', en.pager.range(1, 1, 1));
    cy.contains('tr', 'alarmQ42').should('contain.text', t.copies(['alarmQ42Bkp']));
    // Filing is the one action.
    cy.contains('button', t.fileTo(['press-1', 'feed-pump', 'oil-tank'])).click();
    cy.contains('p', t.done).should('be.visible');
    cy.contains(t.filed('local-operator')).should('be.visible');
    cy.contains('button', t.fileTo(['press-1', 'feed-pump', 'oil-tank'])).should('not.exist');
    // Back to the list.
    cy.contains('button', t.back).click();
    cy.contains('section', NAME).should('be.visible');
  });
});
