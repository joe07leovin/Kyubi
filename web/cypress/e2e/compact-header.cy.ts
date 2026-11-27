import contract from '../../src/api/contract.json';
import { machines, ruleDetail, ruleList } from '../../src/test/samples';
import { en } from '../../src/strings/en';
import { login, reviewClock, toSources } from '../support/disposable';

const cases = [
  ['home', '/', '[data-flow-node]'],
  ['site', '/site', '.site-overview'],
  ['model-plant', '/model?tab=plant', '.machine-select'],
  ['model-schemas', '/model?tab=schemas', '.machine-select'],
  ['model-drawings', '/model?tab=drawings', '.documents-search'],
  ['site-tags', '/site?tab=tags', '.tags-placement table'],
  ['rules', '/rules', '.rule-list'],
  ['decisions', '/decisions', '.tab-body'],
  ['learning', '/learning', '.tab-body'],
  ['settings', '/settings', '.settings'],
] as const;

function capture(name: string) {
  cy.document().then((doc) => doc.fonts.ready);
  cy.get('.top-bar').should('have.length', 1);
  cy.get('.shell > header').should('have.length', 1);
  cy.get('.page-tabs > .view-tabs').should('have.length.at.most', 1);
  cy.get('#view').should(($view) => {
    const root = $view[0];
    const win = root.ownerDocument.defaultView;
    if (win === null) { throw new Error('Missing document window'); }
    const chrome = root.querySelectorAll('.drop-anywhere > header, .drop-anywhere > nav, .drop-anywhere > .view-tabs, .drop-anywhere > .tab-panel > .view-tabs, .doc-file');
    expect(chrome.length, 'at most one subject row below the app bar').to.be.at.most(1);
    for (const el of Array.from(root.querySelectorAll('*'))) {
      if (el.getClientRects().length && Array.from(el.childNodes).some((n) => n.nodeType === Node.TEXT_NODE && n.textContent?.trim())) {
        expect(win.getComputedStyle(el).fontSize, el.tagName).to.equal('14px');
      }
    }
  });
  cy.screenshot(`compact-header.built-${name}-1366x768-light`, { capture: 'viewport', overwrite: true });
}

describe('Shared compact header', () => {
  beforeEach(() => { cy.viewport(1366, 768); reviewClock(); });
  for (const [name, route, ready] of cases) {
    it(name, () => {
      if (name === 'rules' || name === 'model-plant' || name === 'model-schemas') {
        // The disposable engine has no rule reader and can have an empty plant after the design walk.
        cy.intercept('POST', '/v1/look', (request) => {
          const body: unknown = request.body;
          const operation = typeof body === 'object' && body !== null && 'operation' in body ? body.operation : '';
          if (name === 'model-plant' && operation === 'machines') { request.reply({ body: machines }); }
          else if (name === 'model-schemas' && operation === 'schemas') { request.reply({ body: contract.schemas }); }
          else if (name === 'rules' && operation === 'rules') { request.reply({ body: ruleList }); }
          else if (name === 'rules' && operation === 'rule') { request.reply({ body: ruleDetail }); }
          else { request.continue(); }
        });
      }
      login('/#' + route);
      cy.get(ready).first().should('be.visible');

      if (name === 'learning') {
        cy.contains('.learning-detail table caption', en.learning.ranges).closest('table').find('tbody tr').each(($row) => {
          const cells = $row.find('td');
          expect(cells.eq(1).text()).to.match(/^(Stopped|Running)$/);
          for (const index of [2, 3]) { expect(cells.eq(index).text()).to.match(/ (Hz|A)$/); }
          expect(cells.eq(4).text()).to.match(/ readings?$/);
        });
      }
      capture(name);
      if (name === 'learning') {
        cy.get(`section[aria-label="${en.learning.outsideTitle}"] tbody tr`).should('have.length', 3);
        capture('learning-outside');
      }
    });
  }
  for (const theme of ['light', 'dark']) {
    it(`opens outside-normal readings in the ${theme} Learning screen`, () => {
      cy.viewport(1366, 768);
      login('/#/settings');
      cy.contains('button', theme === 'dark' ? en.settings.dark : en.settings.light).click();
      cy.get('nav a[href="#/learning"]').click();
      cy.get('html').should('have.attr', 'data-theme', theme);
      cy.contains('button', en.learning.fault).should('be.visible');
      cy.contains('button', en.learning.noFault).should('be.visible');
      cy.document().then((doc) => doc.fonts.ready);
      cy.get('.learning-detail').closest('main').scrollTo('top', { ensureScrollable: false });
      cy.scrollTo('top', { ensureScrollable: false });
      cy.get('.learning-detail h2').first().should((heading) => {
        const bar = heading[0].ownerDocument.querySelector('.top-bar');
        expect(heading[0].getBoundingClientRect().top).to.be.at.least(bar?.getBoundingClientRect().bottom ?? 0);
      });
      cy.screenshot(`learning-screen.built-1366x768-${theme}`, { capture: 'viewport', overwrite: true });
      cy.get('nav a[href="#/decisions"]').click();
      cy.contains('.view-tabs button', en.decisions.kinds.learning).click();
      cy.contains('button', en.learning.noFault).should('be.visible');
      if (theme === 'dark') {
        cy.contains('tbody tr', 'VSD-1').within(() => {
          cy.contains('button', en.learning.noFault).click();
        });
        cy.contains('[role="status"]', en.learning.answerSaved).should('be.visible');
        cy.get('nav a[href="#/learning"]').click();
        cy.contains('tbody tr', 'VSD-1').within(() => {
          cy.contains('span', en.learning.noFault).should('be.visible');
          cy.contains('button', en.learning.trend).click();

        });
        cy.get('.detail-row iframe').should('be.visible');
      }
    });
  }
  it('shows one installed MQTT reader among thirty catalogue packages after reopening Sources', () => {
    const mqtt = { ...contract.setup_choices.adapters[0], direction: 'in', id: 'native-mqtt-in', version: '0.1.0',
      setup: { ...contract.setup_choices.adapters[0].setup, label: 'MQTT and Sparkplug B subscribe' } };
    const bundled = Array.from({ length: 30 }, (_, n) => ({
      ...contract.packages.bundled[0], group: 'plant', id: n === 0 ? mqtt.id : `reader-${String(n)}`,
      title: n === 0 ? mqtt.setup.label : `Reader ${String(n)}`, version: mqtt.version,
      suggested: false, installed: n === 0,
    }));
    cy.intercept('POST', '/v1/look', (request) => {
      const body: unknown = request.body;
      if (typeof body !== 'object' || body === null || !('operation' in body)) { return; }
      if (body.operation === 'packages') { request.reply({ body: { ...contract.packages, bundled } }); }
      if (body.operation === 'setup_choices') {
        request.reply({ body: { ...contract.setup_choices, adapters: Array.from({ length: 6 }, () => mqtt) } });
      }
    });
    toSources();
    const check = () => {
      cy.contains('h4', en.setup.adapters('in', bundled.length)).should('be.visible');
      cy.get('button[aria-label="Add MQTT and Sparkplug B subscribe"]').should('have.length', 1);
      cy.get('#adapters-in-search').clear().type('Reader 29');
      cy.contains('button', en.setup.howToInstall).should('be.visible');
      cy.get('#adapters-in-search').clear();
    };
    check();
    cy.reload();
    check();
  });
  for (const state of ['found', 'refused'] as const) {
    it(`shows a source connection that is ${state}`, () => {
      toSources();
      cy.get('.adapter-grid .pkg-act button').first().click();
      const form = `[role="group"][aria-label="${en.setup.newSource}"]`;
      if (state === 'refused') {
        cy.contains(form + ' label', /^Address/u).then(($label) => {
          const details = $label.closest('details:not([open])');
          if (details.length) { cy.wrap(details).children('summary').click(); }
          cy.get('#' + String($label.attr('for'))).clear().type('192.0.2.1');
        });
      }
      cy.contains(form + ' button', /^Connect$/u).click();
      if (state === 'found') {
        cy.get('.points tbody input[type=checkbox]').first().check();
        cy.contains(en.setup.sourceSelection(1, 1)).should('be.visible');
        cy.get('.points table').scrollIntoView({ offset: { top: -80, left: 0 } });
        cy.get('.points table').within(() => {
          cy.get('th[scope=col]').each(($header, index) => {
            if ([en.setup.pointColumns.name, en.setup.pointColumns.place].some((name) => name === $header.text().trim())) {
              cy.get('tbody tr').find(`td:nth-child(${String(index + 1)})`).should(($cells) => {
                expect($cells.toArray().some((cell) => cell.textContent.trim())).to.equal(true);
              });
            }
          });
        });
      } else {
        cy.contains('.field-problem', en.setup.sourceUnchanged).scrollIntoView().should('contain.text', 'refused. Nothing');
      }
      cy.screenshot(`source-connect.built-${state}-1366x768-light`, { capture: 'viewport', overwrite: true });
    });
  }
  for (const theme of ['light', 'dark']) {
    it(`captures Site Tags for owner comparison in ${theme}`, () => {
      login('/#/site?tab=tags');
      cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFault: null })); });
      cy.reload();
      cy.get('html').should('have.attr', 'data-theme', theme);
      cy.get('.tags-placement table').should('be.visible');
      cy.get('.tags-pattern').should('not.have.attr', 'open');
      cy.get('.tags-subject [data-primary]').should('have.length', 1);
      cy.document().then((doc) => doc.fonts.ready);
      cy.screenshot(`site-tags.built-1366x768-${theme}`, { capture: 'viewport', overwrite: true });
    });
  }
  it('puts the opened PLC file directly below the Model tabs', () => {
    login('/#/model?tab=drawings');
    cy.get(`button[aria-label="${en.documents.openOf('LINE-A-program.xml')}"]`).click();
    cy.contains('td', 'press-1').should('be.visible');
    cy.get('.page-tabs button[aria-pressed=true]').should('contain.text', en.model.tabs.drawings);
    capture('model-plc');
  });
});

describe('Languages review variants', () => {
  for (const pilot of [false, true]) {
    const sample = pilot ? 'model-languages-pilot-revised' : 'model-languages';
    for (const [width, height] of [[1366, 768], [390, 844]]) {
      for (const theme of ['light', 'night']) {
        it(`shows ${sample} at ${String(width)} in ${theme}`, () => {
          cy.viewport(width, height);
          cy.task<string>('languageMock', pilot).then((html) => {
            cy.intercept('GET', '/ux-languages-review.html', {
              headers: { 'content-type': 'text/html; charset=utf-8' }, body: html,
            });
            cy.visit('/ux-languages-review.html#' + theme);
          });
          cy.get('#selected').should('contain.text', 'pt-PT');
          cy.contains('#rows', 'D-14').should('exist');
          cy.get('.ky').should('have.attr', 'data-theme', theme === 'night' ? 'dark' : 'light');
          cy.document().then((doc) => doc.fonts.ready);
          cy.document().should((doc) => {
            expect(doc.documentElement.scrollWidth).to.be.at.most(width);
          });
          cy.screenshot(`${sample}.built-${String(width)}x${String(height)}-${theme}`, { capture: 'fullPage', overwrite: true });
          if (pilot) {
            cy.get('#import').should('not.be.visible');
            cy.contains('Design notes').should('not.exist');
            cy.get('#rows input').should('not.exist');
            cy.contains('.term', 'Bomba').contains('button', 'Edit').click();
            cy.get('input[aria-label="Site wording for Pump"]').should('have.value', 'Bomba');
          }
          cy.get('#filters').contains('button', 'Accepted').click();
          cy.contains('#rows', 'Marta Silva').should('be.visible');
        });
      }
    }
  }
});

describe('Generated plant screens', () => {
  for (const sample of ['transfer', 'transfer-fault', 'wash-recovery']) {
    for (const [width, height] of [[1366, 768], [390, 844]]) {
      for (const theme of ['light', 'night']) {
        it(`shows ${sample} at ${String(width)} in ${theme}`, () => {
          cy.viewport(width, height);
          cy.task<string>('plantMock', sample).then((html) => {
            cy.intercept('GET', '/plant-review.html', {
              headers: { 'content-type': 'text/html; charset=utf-8' }, body: html,
            });
            cy.visit('/plant-review.html#' + theme);
          });
          cy.get('html').should('have.attr', 'data-theme', theme);
          cy.document().then((doc) => doc.fonts.ready);
          cy.document().should((doc) => {
            expect(doc.documentElement.scrollWidth).to.be.at.most(width);
          });
          cy.screenshot(`${sample}.built-${String(width)}x${String(height)}-${theme}`, { capture: 'fullPage', overwrite: true });
        });
      }
    }
  }
});
