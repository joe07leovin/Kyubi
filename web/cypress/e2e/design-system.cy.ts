import contract from '../../src/api/contract.json';
// Real browser rendering, local fonts, and Rust fake-engine facts. Never live plant data.
import type axe from 'axe-core';
import { en } from '../../src/strings/en';

import { KNOWN_SITE, knownDraft, login, reviewClock } from '../support/disposable';
import { askClaude, sources, unsure } from '../../src/test/samples';

declare global { interface Window { axe?: typeof axe } }

function contrast() {
  // A same-origin test-only response runs axe in the application's window. No eval, inline
  // script or CSP relaxation, and no axe code is bundled with the shipped application.
  cy.task('axeSource').then((source) => {
    if (typeof source !== 'string') { throw new Error('axe browser source missing'); }
    cy.intercept('GET', '/__screen_check__/axe.js', { body: source, headers: { 'content-type': 'text/javascript' } });
  });
  cy.document().then((doc) => new Promise<void>((resolve, reject) => {
    const script = doc.createElement('script'); script.src = '/__screen_check__/axe.js';
    script.onload = () => { resolve(); }; script.onerror = () => { reject(new Error('same-origin axe fixture failed')); }; doc.head.append(script);
  }));
  cy.window().then(async (win) => {
    if (win.axe === undefined) { throw new Error('axe was not loaded in the application window'); }
    // Measure the screen as it settles: a control fading from disabled to ready is not its colour.
    await Promise.all(win.document.getAnimations().map((animation) => animation.finished.catch(() => undefined)));
    const result = await win.axe.run(win.document, { runOnly: { type: 'rule', values: ['color-contrast'] } });
    const incomplete = result.incomplete.flatMap((item) => item.nodes.map((node) => ({ target: node.target, summary: node.failureSummary })));
    expect(JSON.stringify(incomplete), 'contrast must be measured, not skipped').to.equal('[]');
    expect(JSON.stringify(result.violations.map((violation) => ({ id: violation.id, nodes: violation.nodes.map((node) => ({ target: node.target, summary: node.failureSummary })) }))), 'contrast below WCAG AA').to.equal('[]');
  });
}

// The owner's logo (docs/designs/logo): the file for the theme, shown, never recoloured.
function logo(theme: string) {
  cy.get('.brand-logo').filter(':visible').first().should(($logo) => {
    const image = getComputedStyle($logo[0]).backgroundImage;
    expect(image, 'the logo file for the theme').to.match(new RegExp(`kyubi-${theme}[^/]*\\.svg`));
    expect($logo[0].getBoundingClientRect().height, 'the logo is drawn').to.be.greaterThan(0);
  });
}

beforeEach(() => { cy.viewport(1440, 1000); reviewClock(); });

/** An Ask provider set up (the disposable engine has none): Ask's panels show their own parts. */
function withAsk() {
  cy.intercept('POST', '/v1/look', (request) => {
    const body: unknown = request.body;
    if (typeof body === 'object' && body !== null && 'operation' in body && body.operation === 'ask_setup') {
      request.reply({ statusCode: 200, body: askClaude });
    } else { request.continue(); }
  });
}

describe('design-system gate', () => {
  // A known set-up draft, whatever another spec left in the same engine (never spec order).
  before(() => { knownDraft(); });
  for (const theme of ['light', 'dark']) {
    for (const [width, height] of [[1280, 720], [1366, 768]] as const) {
      it(`walks a refused name confirmation to the evidence setting, ${theme}, ${String(width)}x${String(height)}`, () => {
        const evidence = theme === 'dark' ? [{ id: 'drawing', label: 'Checked against the site drawing', needs_shift: false }] : [];
        const names = { ...contract.tag_pattern, missing: [], fit: 1, evidence, rows: { ...contract.tag_pattern.rows, next: null } };
        cy.viewport(width, height);
        cy.intercept('POST', '/v1/look', (request) => {
          const body: unknown = request.body;
          if (typeof body === 'object' && body !== null && 'operation' in body && body.operation === 'tag_pattern') {
            const rows = 'show' in body && body.show === 'fit' ? names.rows.items.filter((row) => row.fits) : names.rows.items;
            request.reply({ statusCode: 200, body: { ...names, rows: { items: rows, next: null } } });
          } else if (typeof body === 'object' && body !== null && 'operation' in body && body.operation === 'unsure') {
            request.reply({ statusCode: 200, body: unsure([], { evidence }) });
          } else { request.continue(); }
        });
        cy.intercept('POST', '/v1/context/review', { statusCode: 400, body: { error: 'refused', code: 'evidence_unknown', message: 'Unknown evidence' } });
        login('/#/site?tab=tags');
        cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFaults: [] })); });
        cy.reload();
        cy.contains('button', en.tags.placeTags(1)).click();
        if (evidence.length) { cy.get('[role=dialog] select').select('drawing'); }
        cy.get('[role="dialog"], dialog[open]').contains('button', en.tags.placeTags(1)).click();
        const expected = evidence.length > 0 ? en.confirmationEvidence.accepted(evidence.map((item) => item.label)) : en.confirmationEvidence.empty;
        cy.contains(expected).should('be.visible');
        cy.screenshot(`evidence-refusal.built-${String(width)}x${String(height)}-${theme}`, { capture: 'viewport', overwrite: true });
        cy.contains('a', en.confirmationEvidence.settings).click();
        cy.contains(en.confirmationEvidence.add).should('be.visible');
        cy.contains(expected).should('be.visible');
      });
    }
  }

  it('ships every font face, uses heading weights and makes no outside requests', () => {
    const outside: string[] = [];
    cy.intercept({ url: /^https?:\/\// }, (request) => {
      if (new URL(request.url).hostname !== '127.0.0.1') { outside.push(request.url); request.destroy(); }
    });
    login('/#/site');
    cy.document().then(async (doc) => {
      for (const [family, weights] of [['Jost', [400, 600]], ['Atkinson Hyperlegible Next', [400, 600]], ['Atkinson Hyperlegible Mono', [400, 600]]] as const) {
        for (const weight of weights) { expect(await doc.fonts.load(`${String(weight)} 16px "${family}"`)).to.have.length.greaterThan(0); }
      }
      const style = doc.defaultView?.getComputedStyle(doc.querySelector('.crumb [aria-current]') ?? doc.body);
      expect(style?.fontFamily).to.contain('Jost');
      // The compact app bar names the page in Jost. Content uses the same size.
      expect(style?.fontWeight).to.equal('600');
      expect(style?.fontSize).to.equal('14px');
      expect(doc.defaultView?.getComputedStyle(doc.body).fontFamily).to.match(/^"?Atkinson Hyperlegible Next/);
      expect(outside).to.deep.equal([]);
    });
  });

  it('set-up plates (owner 2026-11-23): every titled region a panel plate, the preview 1 : 2, the sample in an inset', () => {
    // The Name step asked for by address: the known draft is past it already.
    login('/#/setup?step=name');
    // Schema opens once the site has a name.
    cy.get('#site-name').clear();
    cy.get('#site-name').type(KNOWN_SITE);
    cy.contains('button', en.setup.nextTo(en.setup.step.schema)).click();
    cy.get('.step-page h3').each(($title) => {
      const plate = $title[0].closest('.plate');
      expect(plate, `${$title.text()} is a plate's title`).not.to.equal(null);
      if (plate === null) { return; }
      const style = getComputedStyle(plate);
      // Flat composition (design standard 2026-11-23): a plate is a transparent region under a
      // fine rule, never a boxed card (was: an 8px rounded card).
      expect(style.backgroundColor).to.equal('rgba(0, 0, 0, 0)');
      expect(style.borderTopWidth).to.equal('1px');
      expect(style.borderInlineStartWidth).to.equal('0px');
      expect(getComputedStyle($title[0]).fontSize).to.equal('14px');
    });
    // No machine types list on the Schema step (owner 2026-11-23).
    cy.get('details.machine-types').should('not.exist');
    cy.contains('button', en.setup.schemaTabs.preview).click();
    cy.get('.schema-preview').should(($plates) => {
      const widths = getComputedStyle($plates[0]).gridTemplateColumns.split(' ').map(parseFloat);
      expect(widths).to.have.length(2);
      expect(Math.round(widths[1] / widths[0])).to.equal(2);
    });
    cy.get('.published .payload').should(($inset) => {
      const style = getComputedStyle($inset[0]);
      expect(style.paddingTop).to.equal('16px');
      expect(style.borderTopLeftRadius).to.equal('8px');
    });
  });

  it('UX polish (owner 2026-11-22): no numbers on rail icons, layered grounds, three action roles, eased Ask', () => {
    login('/#/');
    // A count is quiet text inside the label, never a badge beside the icon.
    cy.get('.rail .nav-count').should('not.exist');
    cy.get('.rail a').each(($link) => {
      for (const child of $link.children()) {
        if (child.classList.contains('rail-label') || child.classList.contains('sr-only')) { continue; }
        expect(child.textContent, 'no number beside a rail icon').not.to.match(/\d/);
      }
    });
    // Page, panel and inset grounds differ: regions read as layers.
    cy.get('main').then(($main) => {
      const page = getComputedStyle($main[0]).backgroundColor;
      cy.get('main .panel').first().should(($panel) => {
        expect(getComputedStyle($panel[0]).backgroundColor, 'panel on its own ground').not.to.equal(page);
      });
    });
    // Secondary actions (design standard 2026-11-23, superseding the blued outline): transparent,
    // the functional outline and primary ink, so only the one filled action reads as primary.
    cy.get('main .btn-2').first().should(($button) => {
      const style = getComputedStyle($button[0]);
      const dark = style.colorScheme === 'dark';
      expect(style.backgroundColor, 'secondary is transparent').to.equal('rgba(0, 0, 0, 0)');
      expect(style.borderTopColor, 'secondary uses the functional outline').to.equal(dark ? 'rgb(130, 149, 174)' : 'rgb(116, 122, 127)');
      expect(style.color, 'secondary has primary ink').to.equal(dark ? 'rgb(238, 234, 224)' : 'rgb(17, 18, 19)');
    });
    // The shared panel eases in over its motion token.
    cy.contains('button', en.ask).click();
    cy.get('.ask-panel').should(($panel) => {
      const style = getComputedStyle($panel[0]);
      expect(style.animationName).to.equal('k-slide-in');
      expect(style.animationDuration).to.equal('0.2s');
    });
    cy.get(`button[aria-label="${en.r3.closeAsk}"]`).click();
    cy.get('aside.ask-panel').should('not.exist');
  });

  it('remembers Ask locally and dismisses only the current fault', () => {
    withAsk();
    let failed = false;
    cy.intercept('POST', '/v1/look', (request) => {
      const body: unknown = request.body;
      if (typeof body !== 'object' || body === null || !('operation' in body) || body.operation !== 'sources') { return; }
      request.reply({ body: failed ? sources : { ...sources, sources: sources.sources.slice(0, 1) } });
    });
    login('/#/');
    cy.get('aside[aria-label="Ask"]').should('not.exist');
    cy.contains('.top-bar button', en.ask).click();
    cy.get('aside[aria-label="Ask"]').should('be.visible').within(() => {
      cy.contains('h2', en.ask);
      cy.get('.ask-input').should('be.visible');
    });
    cy.url().should('not.contain', 'ask=');
    cy.reload();
    cy.get('aside[aria-label="Ask"]').should('be.visible');
    cy.get(`button[aria-label="${en.r3.closeAsk}"]`).click();
    cy.get('aside.ask-panel').should('not.exist').then(() => { failed = true; });
    cy.get(`button[aria-label="${en.notifications.dismissToast}"]`).click();
    cy.get('.notification-toast').should('not.exist');
    // Closing the passing notice leaves the fault banner (review 2026-11-29); the banner closes on its own x.
    cy.get('.band').should('be.visible');
    cy.get(`.band button[aria-label="${en.r3.hideFault}"]`).click();
    cy.get('.band').should('not.exist');
    cy.get('.state-fault').should('have.length.greaterThan', 0);
    cy.reload();
    cy.get('.state-fault').should('have.length.greaterThan', 0);
    cy.get('.notification-toast').should('not.exist');
    cy.get('.band').should('not.exist');
    cy.get('aside[aria-label="Ask"]').should('not.exist');
    cy.window().then((win) => { expect(win.localStorage.getItem('kyubi.viewer.preferences.v1')).not.to.contain('disposable-screen-check-only'); });
  });

  // The built Kept tab beside its design (docs/designs/v27/site-kept.html): Trend and Latest
  // drawn from the fake engine, at the small sizes first, in both themes.
  for (const theme of ['light', 'dark']) {
    for (const [width, height] of [[1280, 720], [1366, 768]] as const) {
      it(`shoots Kept with Trend and Latest, ${theme}, ${String(width)}x${String(height)}`, () => {
        cy.viewport(width, height);
        login('/#/site?tab=kept');
        cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFaults: [] })); });
        cy.reload();
        cy.get('html').should('have.attr', 'data-theme', theme);
        logo(theme);
        cy.get('.trend-add select').select(1);
        cy.get('[data-visualiser="trend"]').should('have.attr', 'data-state', 'ready');
        cy.get('[data-visualiser="table"]').should('have.attr', 'data-state', 'ready');
        cy.get('iframe[title="Trend"]').should('be.visible');
        cy.wait(1500);
        cy.scrollTo('top', { ensureScrollable: false });
        cy.screenshot(`site-kept.built-${String(width)}x${String(height)}-${theme}`, { capture: 'viewport', overwrite: true });
        // The sealed log's account below the views: what it holds, the chain check, its head.
        cy.contains(en.source.kept.holdsFrom(1)).should('be.visible');
        cy.get('#kept-chain').scrollIntoView();
        cy.screenshot(`site-kept-log.built-${String(width)}x${String(height)}-${theme}`, { capture: 'viewport', overwrite: true });
      });

      // The other Site tabs with the engine's flows and writes, beside docs/designs/v27/site*.html.
      it(`shoots the Site, In, Out and Writes tabs, ${theme}, ${String(width)}x${String(height)}`, () => {
        cy.viewport(width, height);
        login('/#/site');
        cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFaults: [] })); });
        // A visit that changes only the hash does not reload: read the preference again.
        cy.reload();
        const f = en.source.facts;
        for (const [name, route, ready] of [
          ['site', '/#/site', '.flow-end'],
          ['site-in', '/#/site?tab=in', f.rate],
          ['site-out', '/#/site?tab=out', f.sends],
          ['site-writes', '/#/site?tab=writes', en.writes.points],
        ] as const) {
          cy.visit(route);
          cy.get('html').should('have.attr', 'data-theme', theme);
          if (ready.startsWith('.')) { cy.get(ready).should('be.visible'); } else { cy.contains(ready).should('be.visible'); }
          cy.wait(500);
          cy.scrollTo('top', { ensureScrollable: false });
          cy.screenshot(`${name}.built-${String(width)}x${String(height)}-${theme}`, { capture: 'viewport', overwrite: true });
        }
      });

      // Model › From drawings beside docs/designs/v27/drawings.html: the fake engine's EXAMPLE
      // documents, each finding with its page and how sure; nothing changes until confirmed.
      it(`shoots From drawings, ${theme}, ${String(width)}x${String(height)}`, () => {
        cy.viewport(width, height);
        login('/#/model?tab=drawings');
        cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFaults: [] })); });
        cy.reload();
        cy.get('html').should('have.attr', 'data-theme', theme);
        cy.get('section[aria-label="pumping-a1.dexpi.xml"]').should('be.visible');
        cy.contains(en.documents.unchanged).should('be.visible');
        cy.contains('button', en.r2.addDrawing).should('be.visible');
        cy.contains(en.documents.filesTo(['kind:dexpi', 'area:Pumping station'])).should('exist');
        cy.get('#documents-find').type('high temperature alarm{enter}');
        cy.contains(en.documents.passage('p101-datasheet.pdf', 2)).should('be.visible');
        cy.wait(500);
        cy.scrollTo('top', { ensureScrollable: false });
        cy.screenshot(`drawings.built-${String(width)}x${String(height)}-${theme}`, { capture: 'viewport', overwrite: true });
      });
    }
  }

  // Learning and Teach (v27 learning.html, teach.html) and a model version waiting in Decisions,
  // from the fake engine's example learning engine.
  for (const theme of ['light', 'dark']) {
    for (const [width, height] of [[1280, 720], [1366, 768]] as const) {
      it(`shoots Learning, Teach and a version waiting in Decisions, ${theme}, ${String(width)}x${String(height)}`, () => {
        cy.viewport(width, height);
        login('/#/learning');
        cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFaults: [] })); });
        cy.reload();
        for (const [name, route, ready] of [
          ['learning', '/#/learning', en.learning.ranges],
          ['learning-curve', '/#/learning?pack=pump-curve', en.learning.explains],
          ['learning-model', '/#/learning?pack=energy-per-machine', en.learning.lastRun],
          ['teach', '/#/learning/teach', en.teach.packs(3)],
          ['decisions-learning', '/#/decisions?filter=learning', en.decisions.approve],
        ] as const) {
          cy.visit(route);
          cy.get('html').should('have.attr', 'data-theme', theme);
          cy.contains(ready).should('be.visible');
          // At most one primary (a page may have none).
          cy.get('main').should(($main) => { expect($main.find('.btn:visible').length).to.be.at.most(1); });
          cy.document().then((doc) => { expect(doc.documentElement.scrollWidth).to.be.at.most(doc.documentElement.clientWidth); });
          cy.wait(500);
          cy.scrollTo('top', { ensureScrollable: false });
          cy.screenshot(`${name}.built-${String(width)}x${String(height)}-${theme}`, { capture: 'viewport', overwrite: true });
        }
        contrast();
      });
    }
  }

  // The set-up form's Name step with the site templates (v27 greenfield.html).
  for (const theme of ['light', 'dark']) {
    for (const [width, height] of [[1280, 720], [1366, 768]] as const) {
      it(`shoots Start from a template, ${theme}, ${String(width)}x${String(height)}`, () => {
        cy.viewport(width, height);
        login('/#/setup');
        cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFaults: [] })); });
        // The templates are on the Name step (an earlier test may have named the site already).
        cy.visit('/#/setup?step=name');
        cy.reload();
        cy.get('html').should('have.attr', 'data-theme', theme);
        cy.contains(en.setup.templates(6)).should('be.visible');
        cy.contains('button', 'Water and wastewater').click();
        cy.contains(en.setup.stackTitle).should('be.visible');
        cy.wait(500);
        cy.scrollTo('top', { ensureScrollable: false });
        cy.screenshot(`setup-1-templates.built-${String(width)}x${String(height)}-${theme}`, { capture: 'viewport', overwrite: true });
      });
    }
  }

  for (const theme of ['light', 'dark']) {
    it(`checks real contrast, one primary action and layout in ${theme}`, () => {
      login('/#/');
      if (theme === 'dark') { cy.get('nav a[href="#/settings"]').click(); cy.contains('button', en.settings.dark).click(); }
      for (const route of ['#/', '#/site', '#/model', '#/site?tab=tags', '#/learning']) {
        cy.get(`nav.rail a[href="${route === '#/site?tab=tags' ? '#/site' : route}"]`).click();
        if (route === '#/site?tab=tags') { cy.contains('.page-tabs button', /^Tags/).click(); }
        cy.get('h1').should('be.visible');
        if (route === '#/learning') {
          cy.contains('main a.btn-2', en.learning.teach).should('have.attr', 'href', '#/learning/teach');
        }
        cy.get('main').find('.btn:visible').should('have.length', route === '#/model' || route === '#/learning' ? 0 : 1);
        contrast();
        cy.document().then((doc) => {
          expect(doc.documentElement.scrollWidth).to.be.at.most(doc.documentElement.clientWidth);
        });
      }
      cy.contains('.top-bar button', en.ask).click();
      contrast();
    });
  }

  // Writes against the fake engine's simulated gateway before anyone enrolled a security key:
  // nothing may be approved, and the page says why; the signed walk is security-keys.cy.ts.
  it('shows writes before anyone may approve, in light and dark', () => {
      const w = en.writes;
      login('/#/site?tab=writes');
      cy.contains(en.keys.notEnrolled).should('be.visible');
      cy.contains(w.set('simulated-source D:200', 45)).should('be.visible');
      cy.contains('button', w.approve).should('not.exist');
      // Nothing may be approved or asked yet: the only primary is the open fault banner's fix.
      cy.get('main .btn:visible').should('have.length', 1).first().closest('.band').should('exist');
      contrast();
      cy.document().then((doc) => { expect(doc.documentElement.scrollWidth).to.be.at.most(doc.documentElement.clientWidth); });
      cy.get('nav a[href="#/settings"]').click();
      cy.contains('button', en.settings.dark).click();
      cy.visit('/#/site?tab=writes');
      cy.get('html').should('have.attr', 'data-theme', 'dark');
      cy.contains(en.keys.notEnrolled).should('be.visible');
      contrast();
  });

  // The first-run wizard of a new box: its calls are answered here (the fake engine's box is set
  // up already), every step checked for contrast, one primary action and no sideways scroll.
  for (const theme of ['light', 'dark']) {
    it(`walks the first-run wizard at small screens in ${theme}`, () => {
      cy.intercept('GET', '/v1/first-run', { statusCode: 200, body: { step: 'admin', code_required: true } });
      cy.intercept('POST', '/v1/first-run/admin', { statusCode: 200, body: { token: 'disposable-session', name: 'Anna' } });
      cy.intercept('GET', '/v1/first-run/recovery', { statusCode: 200, body: { key: 'K7QF-2M9X-VR4D-8HTL-PW3C' } });
      cy.intercept('POST', '/v1/first-run/finish', { statusCode: 200, body: { step: 'done' } });
      const t = en.firstRun;
      // Kyubi's mark and name, one primary action, contrast, no sideways scroll; the built picture
      // of the step at both small sizes (kept beside docs/designs/v27/install-wizard.html).
      const step = (shot: string) => {
        cy.get('h1').should('be.visible');
        cy.contains('.brand-line', en.shell.brand).should('be.visible');
        logo(theme);
        cy.get('main').find('.btn:visible').should('have.length', 1);
        contrast();
        for (const viewport of [[1280, 720], [1366, 768]] as const) {
          cy.viewport(viewport[0], viewport[1]);
          cy.document().then((doc) => {
            expect(doc.documentElement.scrollWidth, 'the page scrolls sideways').to.be.at.most(doc.documentElement.clientWidth);
          });
          cy.screenshot(`install-wizard.built-${shot}-${String(viewport[0])}x${String(viewport[1])}-${theme}`, { capture: 'viewport', overwrite: true });
        }
      };
      // An open way on is the full primary colour, once its fade from closed has run.
      const open = () => {
        // `have.attr` hands on the attribute, not the button: the style is checked on its own.
        cy.contains('button', t.next).should('not.be.disabled').and('not.have.attr', 'aria-describedby');
        cy.contains('button', t.next).should(($button) => {
          const style = getComputedStyle($button[0]);
          expect(style.opacity, 'the open Next is not faded').to.equal('1');
          const doc = $button[0].ownerDocument;
          const probe = doc.createElement('span');
          probe.style.backgroundColor = 'var(--accent-primary)';
          doc.body.append(probe);
          expect(style.backgroundColor, 'the open Next is the primary token').to.equal(getComputedStyle(probe).backgroundColor);
          probe.remove();
        });
      };
      cy.visit('/#/', {
        onBeforeLoad(win) {
          win.sessionStorage.clear();
          win.localStorage.clear();
          win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFaults: [] }));
        },
      });
      cy.task('token').then((token) => {
        cy.intercept('POST', '/v1/look', (request) => {
          if (JSON.stringify(request.body).includes('"setup_draft"')) {
            // EXAMPLE source the set-up form browsed: twelve points found.
            const found = Array.from({ length: 12 }, (_, i) => ({ channel: { address: `D:${String(100 + i)}`, encoding: 'u16' }, name: null, group: null }));
            const press = { id: 'press-1', adapter: 'reader', version: '1.0.0', values: {}, secrets: {}, points: [], found, test: null };
            request.reply({ statusCode: 200, body: { view: 'd', draft: { site_name: null, schema: null, template: null, stack: [], sources: [press], outputs: [], parts: {}, signed: null, changed: null } } });
            return;
          }
          // Everything else (the templates on offer) from the fake engine, with its own token: the
          // wizard's session above is this test's, not one the fake engine issued.
          request.headers.authorization = `Bearer ${String(token)}`;
        });
      });
      cy.contains('h1', t.admin.title);
      // Closed: it says why beside the button, not only by fading.
      cy.contains('.step-why', t.why.needs([t.why.code, t.why.name, t.why.password])).should('be.visible');
      cy.viewport(1280, 720);
      cy.screenshot(`install-wizard.built-step1-why-1280x720-${theme}`, { capture: 'viewport', overwrite: true });
      cy.get('#first-run-code').type('4821-7736');
      cy.get('#first-run-name').type('Anna');
      cy.get('#first-run-password').type('correct horse battery', { log: false });
      cy.get('#first-run-password').blur();
      open();
      step('step1');
      cy.contains('button', t.next).click();
      cy.contains('h1', t.recovery.title);
      cy.contains('.recovery-key', 'K7QF-2M9X-VR4D-8HTL-PW3C');
      cy.contains('.step-why', t.why.needs([t.why.stored])).should('be.visible');
      cy.viewport(1280, 720);
      cy.screenshot(`install-wizard.built-step2-why-1280x720-${theme}`, { capture: 'viewport', overwrite: true });
      cy.contains('label', t.recovery.stored).click();
      open();
      step('step2');
      cy.contains('button', t.next).click();
      cy.contains('h1', t.site.title);
      // The three starts: what the set-up form found, Ask, a template; and Later.
      cy.contains('.choice-card', t.site.found).should('contain.text', t.site.foundSource('press-1', 12));
      cy.contains('.choice-card', t.site.ask);
      cy.contains('.choice-card', t.site.template);
      cy.contains('button', t.site.later);
      step('step3');
    });
  }

  // The live rule draft from Ask: its calls answered here (the fake engine has no model), the
  // review checked while cards arrive and once checked, in light and dark, at small screens.
  for (const theme of ['light', 'dark']) {
    it(`shows a rule draft from Ask as cards in ${theme}`, () => {
      const sentence = 'For each pump, flag seal temperature above 80 degrees Celsius';
      const base = { sentence, only_if: null, id: null, provider: null, problem: null, assumptions: [] };
      const answers = [
        { ...base, state: 'drafting', for_each: 'every pump', when: null, then: null, elapsed_ms: 900 },
        { ...base, state: 'ready', for_each: 'every pump', when: 'temperature is above 80', then: 'Raise the flag "high seal temperature"', assumptions: ['Owner: operator', 'Exactly 80 °C does not flag'], id: 'hot-seal', provider: 'claude-sonnet', elapsed_ms: 4300 },
      ];
      cy.intercept('POST', '/v1/ask/start', { statusCode: 200, body: { id: 'ask-1' } });
      cy.intercept('POST', '/v1/ask/draft', (request) => { request.reply({ statusCode: 200, body: answers.length > 1 ? answers.shift() : answers[0] }); });
      withAsk();
      login('/#/rules');
      if (theme === 'dark') { cy.get('nav a[href="#/settings"]').click(); cy.contains('button', en.settings.dark).click(); cy.get('nav a[href="#/rules"]').click(); }
      cy.contains('.top-bar button', en.ask).click();
      cy.get('#ask-text').type(sentence);
      cy.contains('aside button', en.rules.ask.start).click();
      cy.contains('[aria-label="' + en.rules.ask.draftOf + '"]', 'every pump');
      cy.contains('[aria-label="' + en.rules.ask.draftOf + '"]', 'high seal temperature');
      cy.contains('aside', 'Owner: operator');
      for (const viewport of [[1280, 720], [1366, 768]] as const) {
        cy.viewport(viewport[0], viewport[1]);
        cy.get('main').find('.btn:visible').should('have.length', 1);
        contrast();
        cy.document().then((doc) => {
          expect(doc.documentElement.scrollWidth, 'the page scrolls sideways').to.be.at.most(doc.documentElement.clientWidth);
        });
      }
    });
  }

  it('shows adapter versions on one line inside Details at 1280 and 1024', () => {
    login('/#/setup?step=sources');
    for (const [width, height] of [[1280, 720], [1024, 768]] as const) {
      cy.viewport(width, height);
      cy.get('.pkg details').should('have.length.at.least', 1).each(($details) => {
        cy.wrap($details).within(() => {
          cy.root().should('not.have.attr', 'open');
          cy.get('summary small').should('not.exist');
          cy.get('summary').click();
          cy.root().should('have.attr', 'open');
          cy.get('small').should('be.visible').and('not.be.empty').then(($version) => {
            const bounds = $version[0].getBoundingClientRect();
            const line = parseFloat(getComputedStyle($version[0]).lineHeight) || 16;
            expect(bounds.height).to.be.at.most(line * 1.5);
            expect(bounds.right).to.be.at.most($details[0].getBoundingClientRect().right + 1);
          });
          cy.get('summary').click();
          cy.root().should('not.have.attr', 'open');
        });
      });
    }
  });
  it('keeps the learning pack badge on one line beside its title at both widths', () => {
    login('/#/learning/teach');
    for (const [width, height] of [[1280, 720], [1024, 768]] as const) {
      cy.viewport(width, height);
      cy.get('.teach .pkg-top small').should('have.length.at.least', 1).each(($badge) => {
        const badge = $badge[0];
        const line = parseFloat(getComputedStyle(badge).lineHeight) || 16;
        expect(badge.textContent.trim()).not.to.equal('');
        expect(badge.getBoundingClientRect().height).to.be.at.most(line * 1.5);
        expect(badge.scrollWidth).to.be.at.most(badge.clientWidth + 1);
      });
    }
  });
  it('Site › Tags position cards: value, meaning and count on one row, the measure under it, nothing overlapping', () => {
    login('/#/site?tab=tags');
    for (const [width, height] of [[1280, 720], [1024, 768]] as const) {
      cy.viewport(width, height);
      cy.get('.position-card').should('have.length.at.least', 3);
      // The signal position carries what the dictionary reads in each value.
      cy.get('.position-measure').should('have.length.at.least', 1);
      cy.get('.position-values').each(($values) => {
        const parts = $values.find('.position-value > *').toArray().map((e) => ({ e, r: e.getBoundingClientRect() }));
        for (const [i, a] of parts.entries()) {
          for (const b of parts.slice(i + 1)) {
            const overlap = a.r.left < b.r.right - 1 && b.r.left < a.r.right - 1 && a.r.top < b.r.bottom - 1 && b.r.top < a.r.bottom - 1;
            expect(overlap, `"${a.e.textContent}" and "${b.e.textContent}" overlap at ${String(width)}`).to.equal(false);
          }
        }
        for (const input of $values.find('input').toArray()) {
          expect(input.getBoundingClientRect().width, `a meaning field at ${String(width)}`).to.be.at.least(96);
        }
      });
    }
  });

  it('grows every box with long site, box, adapter and signal names; nothing is cut or overflows', () => {
    const long = 'Northern-packaging-hall-line-12-filler-and-capper-main-controller';
    cy.intercept('POST', '/v1/look', (request) => {
      request.continue((response) => {
        const longer: unknown = JSON.parse(JSON.stringify(response.body)
          .replaceAll('simulated-source', `${long}-reader`)
          .replaceAll('simulated-stopped', `${long}-backup`)
          .replaceAll('simulated-output', `Group-cloud-data-lake-for-the-northern-region-${long}`)
          .replaceAll('Simulated site', 'Cork packaging and filling plant, northern hall, building twelve')
          .replaceAll('simulated-edge', 'edge-box-in-the-northern-packaging-hall-cabinet-12')
          .replaceAll('"Simulator"', '"Sparkplug B over MQTT 5 with TLS and client certificates"'));
        response.body = longer;
      });
    });
    login('/#/site');
    for (const viewport of [[1280, 720], [1366, 768]] as const) {
      cy.viewport(viewport[0], viewport[1]);
      for (const route of ['#/site', '#/site?tab=in', '#/site?tab=out']) {
        cy.window().then((win) => { win.location.hash = route; });
        cy.get('.flow-end').should('have.length.greaterThan', 0);
        cy.contains('.flow-end', 'Northern-packaging-hall');
        // The selected box's Open action (the primary while no fault banner leads) holds the long
        // name on one line, cut inside the panel, whether or not the banner has come in yet.
        if (route === '#/site') { cy.get('.site-detail > a > .truncate').should('have.length', 1); }
        cy.document().then((doc) => {
          expect(doc.documentElement.scrollWidth, 'the page scrolls sideways').to.be.at.most(doc.documentElement.clientWidth);
          for (const box of Array.from(doc.querySelectorAll<HTMLElement>('.flow-end, .flow-hub, .detail-head, .site-detail, .top-bar'))) {
            const outer = box.getBoundingClientRect();
            expect(box.scrollWidth, `${box.className} is wider than itself`).to.be.at.most(box.clientWidth + 1);
            for (const part of Array.from(box.querySelectorAll<HTMLElement>('*'))) {
              const inner = part.getBoundingClientRect();
              if (inner.width > 0) { expect(inner.right, `${part.className} leaves ${box.className}`).to.be.at.most(outer.right + 1); }
            }
          }
        });
      }
    }
  });
});
