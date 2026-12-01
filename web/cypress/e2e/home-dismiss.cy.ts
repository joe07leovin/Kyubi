// Home's top area (owner 2026-11-30), in a browser against the fake engine (one source stopped,
// one output held): the fault banner closes per fault and comes back when a fault changes, the
// counts stay; the map folds to its title row and stays folded for this viewer; nothing overlaps
// or is cut (boxes, column headings, the detail's subtitle, the top bar), on desktop and phone.
import { en } from '../../src/strings/en';
import { at, login, reviewClock } from '../support/disposable';

const r = en.r2;
const KEY = 'kyubi.viewer.preferences.v1';
const SIZES = [[1366, 768], [390, 844]] as const;
const banner = () => cy.get(`section[role="alert"][aria-label="${r.faultTitle}"]`);
const mapPanel = () => cy.get(`section.panel[aria-label="${en.home.map}"]`);
const fold = () => mapPanel().find('button.panel-fold');

type Rect = Pick<DOMRect, 'left' | 'right' | 'top' | 'bottom' | 'width' | 'height'>;
const meets = (a: Rect, b: Rect) => a.width > 0 && a.height > 0 && b.width > 0 && b.height > 0
  && a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
const rect = (el: Element): Rect => el.getBoundingClientRect();
/** Whether an element's own text is cut: it needs more room than it has. */
const cut = (el: Element) => el.scrollWidth > el.clientWidth + 1;

function open(theme: 'light' | 'dark', width: number, height: number, folded: readonly string[] = []) {
  cy.viewport(width, height);
  reviewClock();
  login('/#/');
  cy.window().then((win) => { win.localStorage.setItem(KEY, JSON.stringify({ theme, askOpen: false, dismissedFaults: [], folded })); });
  cy.reload();
  cy.get('html').should('have.attr', 'data-theme', theme);
  cy.document().then((doc) => doc.fonts.ready);
}

/** Once `later()` is called, the stopped source reports it stopped again a minute later. */
function stopsAgainLater(): { readonly later: () => void } {
  let again = false;
  cy.intercept('POST', '/v1/look', (request) => {
    if (at(request.body, 'operation') !== 'sources' || !again) { return; }
    request.continue((reply) => {
      const body: unknown = reply.body;
      const sources: unknown = at(body, 'sources');
      if (typeof body !== 'object' || body === null || !Array.isArray(sources)) { return; }
      reply.send({ ...body, sources: sources.map((source: unknown) => {
        const since = at(source, 'down_since_ms');
        return typeof source === 'object' && source !== null && typeof since === 'number' ? { ...source, down_since_ms: since + 60_000 } : source;
      }) });
    });
  });
  return { later: () => { again = true; } };
}

function checkLayout() {
  // No state badge on a map box: its state is its tint, and its name says it to a screen reader.
  cy.get('[data-flow-node]').should('have.length.at.least', 4);
  cy.get('[data-flow-node] .state').should('not.exist');
  cy.get('[data-flow-node^="site:"]').should('have.attr', 'data-tone', 'fault')
    .find('button').invoke('text').should('contain', r.flowStates.stopped);
  cy.get('[data-flow-node]').each(($node) => {
    const name = $node[0].querySelector('strong');
    if (name === null) { throw new Error('a box without its name'); }
    const text = name.textContent;
    expect(cut(name), `${text} is cut`).to.equal(false);
    for (const other of Array.from($node[0].querySelectorAll<HTMLElement>('.help, .node-message, .node-action'))) {
      expect(meets(rect(name), rect(other)), `${text} overlaps ${other.textContent}`).to.equal(false);
    }
    // A name never breaks inside a word ("Simul-ed site"): no more lines than words.
    const words = text.split(/[\s-]+/u).length;
    const lines = Math.round(rect(name).height / parseFloat(getComputedStyle(name).lineHeight));
    expect(Number.isFinite(lines), 'a line height in pixels').to.equal(true);
    expect(lines, `${text} broke inside a word`).to.be.at.most(words);
  });
  cy.get('.flow-heading').each(($heading) => { expect(cut($heading[0]), `${$heading.text()} is cut`).to.equal(false); });
  // The selected site's subtitle in the detail beside the map: whole, inside its panel.
  cy.get('.list-detail-overview > .column:last-child .panel').first().then(($panel) => {
    const sub = $panel[0].querySelector('.panel-title .help');
    if (sub === null) { throw new Error('the site detail has no subtitle'); }
    expect(cut(sub), 'detail subtitle is cut').to.equal(false);
    expect(rect(sub).right).to.be.at.most(rect($panel[0]).right);
    const badge = $panel[0].querySelector('.panel-head > .state');
    if (badge !== null) { expect(meets(rect(sub), rect(badge)), 'subtitle under its badge').to.equal(false); }
  });
  // The top bar: this box's name whole, nothing under the bell or Ask, all inside the window.
  cy.get('header.top-bar').then(($bar) => {
    const win = $bar[0].ownerDocument.defaultView;
    if (win === null) { throw new Error('no window'); }
    const name = $bar[0].querySelector('.box-name .truncate');
    const bell = $bar[0].querySelector('#notifications-toggle');
    const ask = $bar[0].querySelector('#ask-toggle');
    if (name === null || bell === null || ask === null) { throw new Error('top bar parts missing'); }
    expect(cut(name), 'box name is cut').to.equal(false);
    expect(meets(rect(name), rect(bell)), 'box name under the bell').to.equal(false);
    expect(meets(rect(bell), rect(ask)), 'bell under Ask').to.equal(false);
    expect(rect(ask).right).to.be.at.most(win.innerWidth);
    expect(rect(name).left).to.be.at.least(rect($bar[0].querySelector('.brand') ?? $bar[0]).right);
  });
  // The banner's words and its links never sit on each other.
  banner().then(($band) => {
    const copy = $band[0].querySelector('.fault-copy');
    const actions = $band[0].querySelector('.fault-actions');
    if (copy === null || actions === null) { throw new Error('banner parts missing'); }
    expect(meets(rect(copy), rect(actions)), 'banner words under its links').to.equal(false);
  });
  // No page-wide sideways scroll; a wide map scrolls inside its panel.
  cy.document().should((doc) => { expect(doc.documentElement.scrollWidth).to.be.at.most(doc.documentElement.clientWidth); });
}

describe('Home top area', () => {
  for (const [width, height] of SIZES) {
    it(`draws nothing over anything at ${String(width)}x${String(height)}`, () => {
      open('light', width, height);
      banner().should('be.visible');
      checkLayout();
      cy.screenshot(`home.built-fault-${String(width)}x${String(height)}-light`, { capture: 'viewport', overwrite: true });
    });

    it(`closes the banner until a fault changes, counts kept, at ${String(width)}x${String(height)}`, () => {
      const source = stopsAgainLater();
      open('light', width, height);
      banner().should('be.visible');
      cy.get('.screen-head .sub').invoke('text').then((summary) => {
        banner().find(`button[aria-label="${en.r3.hideFault}"]`).click();
        banner().should('not.exist');
        // Only the banner hides: the summary keeps the fault, the bell keeps its dot.
        cy.get('.screen-head .sub').should('have.text', summary);
        cy.get('#notifications-toggle .notification-dot[data-tone="fault"]').should('exist');
        cy.reload();
        cy.get('[data-flow-node]').should('have.length.at.least', 4);
        cy.get('.screen-head .sub').should('have.text', summary);
        banner().should('not.exist');
        cy.window().then((win) => {
          const kept: unknown = JSON.parse(win.localStorage.getItem(KEY) ?? 'null');
          expect(at(kept, 'dismissedFaults')).to.have.length.at.least(1);
        });
        cy.screenshot(`home.built-closed-${String(width)}x${String(height)}-light`, { capture: 'viewport', overwrite: true });
        // The stopped source stops again later: a changed fault shows the banner again.
        cy.then(source.later);
        banner().should('be.visible');
      });
    });

    it(`folds the map to its title row and keeps it folded, at ${String(width)}x${String(height)}`, () => {
      open('light', width, height);
      fold().should('have.attr', 'aria-expanded', 'true').and('contain.text', en.home.map);
      cy.get('.flow-map').should('be.visible');
      fold().click();
      fold().should('have.attr', 'aria-expanded', 'false');
      cy.get('.flow-map').should('not.be.visible');
      mapPanel().contains(en.r3.pickSite).should('not.exist');
      cy.reload();
      fold().should('have.attr', 'aria-expanded', 'false');
      cy.get('.flow-map').should('not.be.visible');
      // The detail beside it still reads the selected site.
      cy.get('.list-detail-overview > .column:last-child .panel').should('be.visible');
      cy.screenshot(`home.built-folded-${String(width)}x${String(height)}-light`, { capture: 'viewport', overwrite: true });
      fold().click();
      fold().should('have.attr', 'aria-expanded', 'true');
      cy.get('[data-flow-node]').first().should('be.visible');
    });

    it(`shows the bell alone, named and with its dot, at ${String(width)}x${String(height)}`, () => {
      open('light', width, height);
      cy.get('#notifications-toggle').should('have.attr', 'aria-label', en.notifications.title);
      // Its one word is the tip, unseen until hover or focus; nothing else in it reads as text.
      cy.get('#notifications-toggle .icon-tip').should('have.text', en.notifications.title).and('not.be.visible');
      cy.get('#notifications-toggle').should(($bell) => {
        const words = Array.from($bell[0].querySelectorAll('*')).filter((el) => el.closest('[aria-hidden="true"]') === null
          && Array.from(el.childNodes).some((n) => n.nodeType === Node.TEXT_NODE && Boolean(n.textContent?.trim())));
        expect(words, 'visible words in the bell').to.have.length(0);
      });
      cy.get('#notifications-toggle .notification-dot').should('be.visible');
    });
  }

  it('shows Home in the dark at 1366x768 with the same rules', () => {
    open('dark', 1366, 768);
    banner().should('be.visible');
    checkLayout();
    cy.screenshot('home.built-fault-1366x768-dark', { capture: 'viewport', overwrite: true });
  });
});
