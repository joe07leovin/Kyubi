// What comes from a source (the output map's design read the other way): the source's page has
// a map of its own (Site › In › source). The source field on the left, Kyubi's part on the right,
// the example the engine read; the picker opens inline under the row and is walked with the
// keyboard; the tags the contract does not read wait with "contract broken: ..."; a proposal is
// signed by its digest.
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

const m = en.map;
const sm = en.map.source;
const row = (key: string) => cy.get(`.map-row[data-field="${key}"]`);

describe('Source map', () => {
  it('shows what waits, walks a line with the keyboard and changes where a field goes', () => {
    cy.viewport(1366, 768);
    login('/#/site?tab=in&selected=source%3Asimulated-sparkplug&map=simulated-sparkplug');
    cy.contains('h1', m.sourceTitle('simulated-sparkplug')).should('be.visible');
    cy.contains('h3', sm.group('tree')).should('be.visible');
    row('tree:machine').should('contain.text', 'Device').and('contain.text', m.part('machine')).and('contain.text', 'Dev1');
    cy.contains('.map-verdict', sm.verdict.some_wait(2)).should('be.visible');
    // What came in, as received before mapping: selecting a line marks the part it reads.
    cy.get('.payload').contains('button', sm.cameIn).should('have.attr', 'aria-pressed', 'true');
    cy.get('.payload').contains(sm.cameInFrom).should('be.visible');
    cy.get('.payload-item').should('have.length.greaterThan', 0);
    row('tree:machine').click();
    cy.get('.payload-on').first().should('have.attr', 'data-field', 'device').and('contain.text', 'Dev');
    cy.get('.payload').contains('button', sm.waitingCount(2)).click();
    cy.get('.payload').contains('contract broken:').should('be.visible');
    // Keyboard: Enter opens the picker inline, Esc closes it and the focus is back on the row.
    row('tree:machine').focus();
    cy.focused().type('{enter}');
    row('tree:machine').should('have.attr', 'aria-expanded', 'true');
    row('tree:machine').parent().find('[role="listbox"]').should('be.visible');
    cy.focused().should('have.attr', 'data-part', 'machine');
    cy.focused().type('{esc}');
    cy.get('[role="listbox"]').should('not.exist');
    cy.focused().should('have.attr', 'data-field', 'tree:machine');
    // An empty part takes a field the contract does not read yet: one line, the next version.
    row('reading:quality').click();
    cy.get('[role="option"][data-part="name"]').click();
    cy.contains('[role="status"]', m.signedNow).should('be.visible');
    cy.contains('.map-cite', 'simulated-sparkplug@2').should('not.contain.text', m.notSigned);
    // Moving the machine to another field is one pick: both lines, one version.
    row('tree:machine').click();
    cy.get('[role="option"][data-part="move:edge_node"]').should('contain.text', sm.moveTo('Edge node')).click();
    cy.contains('.map-cite', 'simulated-sparkplug@3').should('not.contain.text', m.notSigned);
    row('tree:machine').should('contain.text', 'Edge node');
  });

  it('signs the proposal for a source with no contract yet', () => {
    cy.viewport(1280, 720);
    login('/#/site?tab=in&selected=source%3Aplc-packing&map=plc-packing');
    cy.contains(sm.verdict.not_signed).should('be.visible');
    cy.contains(sm.signFirst).should('be.visible');
    row('tree:machine').should('not.have.attr', 'role');
    cy.contains('button', m.sign).click();
    cy.contains('[role="status"]', m.signedNow).should('be.visible');
    cy.contains('.map-cite', 'plc-packing@1').should('not.contain.text', m.notSigned);
  });
});
