// What goes where (owner-approved docs/designs/site-out-map.md): an output's map is a page of its
// own (Site › Out › output). One sentence per target field, grouped by the target's objects, the
// example from the engine; the picker opens inline under the row and is walked with the keyboard;
// Will send is built by the engine and highlights the line's part; Sign applies every change at
// once as the contract's next version; after signing, What arrived. Table names are renamed here.
import { en } from '../../src/strings/en';
import { login } from '../support/disposable';

const m = en.map;
const row = (field: string) => cy.get(`.map-row[data-field="${field}"]`);
/** Each row's example belongs to its own part: it is the value the output's code rendered for
 * that row's field in Will send, nothing else. */
function examplesAreTheirOwn() {
  cy.get('.map-row').each(($row) => {
    const field = $row.attr('data-field') ?? '';
    const example = $row.find('.map-example .mono').text();
    if (example === '' || field.startsWith('table:')) { return; }
    cy.get(`.payload-piece[data-field="${field}"]`).first().invoke('text').should('contain', example);
  });
}

describe('Output map', () => {
  it('walks the map with the keyboard, previews a choice, signs and shows what arrived', () => {
    cy.viewport(1366, 768);
    login('/#/site?tab=out&selected=output%3Asimulated-output');
    // From the output's page to its map.
    cy.contains('a', m.open).click();
    cy.contains('h1', m.title('simulated-output')).should('be.visible');
    cy.contains('h3', 'Readings').should('be.visible');
    cy.contains('.map-feed', m.each('reading')).should('be.visible');
    // Examples come from the engine's own rendering.
    row('area.name').should('contain.text', m.eg).and('contain.text', 'EXAMPLE-A1');
    // One proposed line is Kyubi's guess: tinted, with why, until a person decides it.
    row('machine.parent_id').should('contain.text', m.guess).and('have.attr', 'data-tone', 'warn');
    cy.contains('.map-guesses', '1').should('be.visible');
    // The payload was read just now, never a stale sample.
    cy.get('.payload-source').should('contain.text', 'ago').and('not.contain.text', ' d ago');
    cy.get('.payload').contains('button', m.payload.send).should('have.attr', 'aria-pressed', 'true');
    cy.get('.payload-item').should('have.length.greaterThan', 0);
    cy.contains('button', m.sign).should('be.disabled');
    // Each row's example belongs to its own part: it is the value the output's code rendered
    // for that row's field, nothing else.
    cy.get('.map-row .map-example .mono').should('have.length.greaterThan', 3);
    examplesAreTheirOwn();

    // Keyboard: Enter opens the picker inline under the row, the current choice focused.
    row('area.name').focus();
    cy.focused().type('{enter}');
    row('area.name').should('have.attr', 'aria-expanded', 'true');
    row('area.name').parent().find('[role="listbox"]').should('be.visible');
    cy.focused().should('have.attr', 'data-part', 'area');
    // Arrow onto another choice: the engine renders it and its piece is highlighted.
    cy.focused().type('{downarrow}');
    cy.get('.payload-on[data-field="area.name"]').should('be.visible');
    // The row keeps its own part's example while another choice is tried.
    row('area.name').should('contain.text', 'EXAMPLE-A1').and('not.contain.text', 'EXAMPLE-P-101');
    cy.focused().invoke('attr', 'data-part').then((part) => {
      cy.focused().type('{esc}');
      cy.get('[role="listbox"]').should('not.exist');
      cy.focused().should('have.attr', 'data-field', 'area.name');
      row('area.name').should('have.attr', 'aria-expanded', 'false');
      // Enter, arrow, Enter: picked; the line is yours, the contract not signed.
      cy.focused().type('{enter}');
      cy.focused().type('{downarrow}');
      cy.focused().type('{enter}');
      cy.focused().should('have.attr', 'data-field', 'area.name');
      row('area.name').should('contain.text', m.yours).and('contain.text', m.part(String(part)));
      // The old part's example never stands beside the new part.
      row('area.name').should('not.contain.text', 'EXAMPLE-A1');
      cy.get('.payload-item').should('have.length.greaterThan', 0);
      examplesAreTheirOwn();
    });
    cy.contains('.map-cite', 'simulated-output@2').should('contain.text', m.notSigned);
    // A click outside closes the picker.
    row('reading.unit').click();
    cy.get('[role="listbox"]').should('be.visible');
    cy.contains('h1', m.title('simulated-output')).click();
    cy.get('[role="listbox"]').should('not.exist');

    // Sign: every changed line at once, the next version; then What arrived.
    cy.contains('button', m.sign).should('be.enabled').click();
    cy.contains('[role="status"]', m.signedNow).should('be.visible');
    cy.contains('.map-cite', 'simulated-output@2').should('not.contain.text', m.notSigned);
    cy.get('.payload').contains('button', m.payload.arrived).should('have.attr', 'aria-pressed', 'true');
    cy.get('.payload-item').should('have.length.greaterThan', 0);
    // What arrived pages through everything by the engine's cursor: older, then back.
    cy.get('.payload-pager').contains('button', m.payload.newer).should('be.disabled');
    cy.get('.payload-pager').contains('button', m.payload.older).click();
    cy.get('.payload-pager').should('contain.text', 'Page 2');
    cy.get('.payload-pager').contains('button', m.payload.newer).should('be.enabled').click();
    cy.get('.payload-pager').should('contain.text', 'Page 1');
  });

  it('renames a table in place and shows why a name carries a suffix', () => {
    cy.viewport(1280, 720);
    login('/#/site?tab=out&selected=output%3Asimulated-archive&map=simulated-archive');
    cy.contains('h3', m.tables).scrollIntoView();
    cy.contains('h3', m.tables).should('be.visible');
    cy.contains('.map-why', 'already used by simulated-output in the same database').should('exist');
    row('table:asset.current').click();
    cy.get('#rename-asset\\.current').clear();
    cy.get('#rename-asset\\.current').type('archive_assets');
    cy.contains('button', m.rename).click();
    row('table:asset.current').should('contain.text', 'archive_assets');
  });
});
