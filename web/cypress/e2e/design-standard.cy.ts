import { en } from '../../src/strings/en';
import { login, reviewClock } from '../support/disposable';

const TEXT = 4.5;
const MARK = 3;
const THEMES = ['light', 'dark'] as const;
type Theme = (typeof THEMES)[number];

const palette = {
  light: ['#f7f7f5', '#e7e9e8', '#d8dbdd', '#c8d2dd', '#111213', '#46494c', '#5c5f62', '#14243d',
    '#8a8e92', '#e3e5e4', '#d0d3d3', '#bcc1c4', '#747a7f', '#1f3c88', '#d0342c', '#a8700f', '#2f6a55',
    '#f5d9d5', '#f2e3c4', '#d6e8de', '#005b9c', '#017862', '#e26922', '#b19168', '#665d72', '#a9604f', '#00344c'],
  dark: ['#0b1625', '#15253b', '#1f3554', '#2b4a76', '#eeeae0', '#b9bcc2', '#9b9ea4', '#eef2f8',
    '#7d8796', '#172638', '#23374f', '#2f4a6e', '#8295ae', '#a9bff0', '#ff8a70', '#e2bf68', '#86c7b0',
    '#44232b', '#3d3420', '#183d3a', '#5fa0d6', '#3fb39b', '#f2884a', '#cdb08a', '#a598b8', '#d08a78', '#6aa3bf'],
} satisfies Record<Theme, readonly string[]>;
const roles = [
  '--bg-1', '--bg-2', '--bg-3', '--sel-bg', '--fg-1', '--fg-2', '--fg-3', '--sel-fg',
  '--mark-decorative', '--edge-1', '--edge-2', '--edge-3', '--outline-functional', '--blued', '--signal', '--gilt', '--sage',
  '--tint-error', '--tint-warning', '--tint-ok', '--cat-1', '--cat-2', '--cat-3', '--cat-4', '--cat-5', '--cat-6', '--cat-7',
];

function luminance(hex: string): number {
  expect(hex).to.match(/^#[\da-f]{6}$/i);
  const channels = [hex.slice(1, 3), hex.slice(3, 5), hex.slice(5, 7)].map((part) => {
    const srgb = parseInt(part, 16) / 255;
    return srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4;
  });
  const [red = 0, green = 0, blue = 0] = channels;
  return red * 0.2126 + green * 0.7152 + blue * 0.0722;
}

function checkPalette(doc: Document, theme: Theme) {
  const root = doc.documentElement;
  const style = doc.defaultView?.getComputedStyle(root);
  const value = (role: string) => style?.getPropertyValue(role).trim().toLowerCase() ?? '';
  expect(style?.colorScheme).to.equal(theme);
  expect(roles.map(value), 'owner-approved palette').to.deep.equal(palette[theme]);
  const pair = (foreground: string, background: string, minimum: number) => {
    const a = luminance(value(foreground));
    const b = luminance(value(background));
    const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    expect(ratio, `${theme}: ${foreground} against ${background}`).to.be.at.least(minimum);
  };

  const ordinary = ['--bg-canvas', '--bg-surface', '--bg-inset'];
  const notices = ['--tint-error', '--tint-warning', '--tint-ok'];
  for (const surface of [...ordinary, ...notices, '--bg-selected']) {
    for (const ink of ['--text-primary', '--text-secondary', '--text-muted', '--link-ink']) { pair(ink, surface, TEXT); }
    pair('--focus-ring', surface, MARK);
  }
  // The third ink is for the page, panel and inset grounds only (never a tint or the selection).
  for (const surface of ordinary) { pair('--text-tertiary', surface, TEXT); }
  for (const surface of [...ordinary, ...notices]) {
    for (const mark of ['--status-error', '--status-warning', '--status-success', '--status-pending', '--status-unknown', '--outline-functional']) {
      pair(mark, surface, MARK);
    }
    pair('--action-secondary-ink', surface, TEXT);
    pair('--action-tertiary', surface, TEXT);
    pair('--action-primary', surface, MARK);
  }
  pair('--on-accent', '--action-primary', TEXT);
  pair('--disabled-ink', '--disabled-bg', TEXT);
  pair('--outline-functional', '--disabled-bg', MARK);
  pair('--sel-fg', '--bg-selected', TEXT);
  for (const mark of ['--status-error', '--status-success', '--status-pending', '--status-unknown', '--sel-fg']) {
    pair(mark, '--bg-selected', MARK);
  }
  pair('--line-read', '--bg-canvas', MARK);
  pair('--chart-mark-edge', '--bg-canvas', MARK);
}

function checkControls(doc: Document) {
  const view = doc.querySelector('#view');
  const window = doc.defaultView;
  if (view === null || window === null) { throw new Error('The app canvas is missing'); }
  const fixture = doc.createElement('div');
  const button = doc.createElement('button');
  const field = doc.createElement('input');
  const selected = doc.createElement('button');
  const swatch = doc.createElement('span');
  button.className = 'btn';
  button.disabled = true;
  field.className = 'input';
  selected.className = 'flow-end';
  selected.setAttribute('aria-pressed', 'true');
  fixture.append(button, field, selected, swatch);
  view.append(fixture);
  const painted = (role: string) => {
    swatch.style.color = `var(${role})`;
    return window.getComputedStyle(swatch).color;
  };
  try {
    expect(window.getComputedStyle(button).color).to.equal(painted('--disabled-ink'));
    expect(window.getComputedStyle(button).backgroundColor).to.equal(painted('--disabled-bg'));
    expect(window.getComputedStyle(button).opacity).to.equal('1');
    expect(window.getComputedStyle(selected).color).to.equal(painted('--sel-fg'));
    expect(window.getComputedStyle(selected).backgroundColor).to.equal(painted('--bg-selected'));
    expect(window.getComputedStyle(selected).borderTopColor).to.equal(painted('--edge-2'));
    field.focus();
    expect(window.getComputedStyle(field).borderTopColor).to.equal(painted('--outline-functional'));
    expect(window.getComputedStyle(field).outlineColor).to.equal(painted('--focus-ring'));
  } finally {
    fixture.remove();
  }
}

function systemTheme(theme: Theme) {
  cy.then(async () => {
    await Cypress.automation('remote:debugger:protocol', {
      command: 'Emulation.setEmulatedMedia', params: { features: [{ name: 'prefers-color-scheme', value: theme }] },
    });
  });
}

beforeEach(() => { reviewClock(); });
afterEach(() => {
  cy.then(async () => {
    await Cypress.automation('remote:debugger:protocol', {
      command: 'Emulation.setEmulatedMedia', params: { features: [] },
    });
  });
});

for (const theme of THEMES) {
  it(`checks every approved contrast role in ${theme} and when the system chooses it`, () => {
    systemTheme(theme);
    login('/#/site');
    cy.get('html').should('not.have.attr', 'data-theme');
    cy.window().should((win) => { expect(win.matchMedia(`(prefers-color-scheme: ${theme})`).matches).to.equal(true); });
    cy.document().then((doc) => { checkPalette(doc, theme); checkControls(doc); });
    systemTheme(theme === 'light' ? 'dark' : 'light');
    cy.window().then((win) => {
      win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFaults: [] }));
    });
    cy.reload();
    cy.get('html').should('have.attr', 'data-theme', theme);
    cy.get('#view').should('be.visible');
    cy.document().then((doc) => {
      checkPalette(doc, theme);
      checkControls(doc);
    });
  });

  it(`captures the working canvas and keyboard focus in ${theme} on desktop and tablet`, () => {
    login('/#/site');
    cy.window().then((win) => {
      win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme, askOpen: false, dismissedFaults: [] }));
    });
    cy.reload();
    for (const [width, height] of [[1440, 900], [1024, 768]] as const) {
      cy.viewport(width, height);
      for (const [name, route, ready] of [
        ['site-standard', '/#/site', '.site-flow'],
        ['outputs-standard', '/#/site?tab=out', '#output-other'],
        ['decisions-standard', '/#/decisions', '.tab-body'],
      ] as const) {
        cy.visit(route);
        cy.get('html').should('have.attr', 'data-theme', theme);
        cy.get(ready).should('be.visible');
        // The same screen every run: every part has its first answer (the page is no longer
        // busy), and on Site the fake engine's open fault shows its banner.
        cy.get('main#view').should('not.have.attr', 'aria-busy');
        cy.contains('#view [role="status"]', en.loading).should('not.exist');
        if (route.startsWith('/#/site')) {
          cy.get(`main#view section.band[aria-label="${en.r2.faultTitle}"]`).should('be.visible');
          // Under the banner, only the column's gap: never a second space of the banner's own.
          cy.get('main#view section.band').then(($band) => {
            const next = $band[0].nextElementSibling;
            if (next === null) { throw new Error('nothing follows the banner'); }
            const gap = parseFloat(getComputedStyle($band[0].parentElement ?? $band[0]).rowGap);
            expect(next.getBoundingClientRect().top - $band[0].getBoundingClientRect().bottom).to.be.closeTo(gap, 0.5);
          });
        }
        cy.document().then((doc) => {
          expect(doc.documentElement.scrollWidth).to.be.at.most(doc.documentElement.clientWidth);
          expect(doc.querySelectorAll('main [data-primary]:not(:disabled)').length).to.be.at.most(1);
        });
        cy.press(Cypress.Keyboard.Keys.TAB);
        cy.focused().should(($focused) => {
          const style = getComputedStyle($focused[0]);
          expect(style.outlineStyle).to.equal('solid');
          expect(style.outlineWidth).to.equal('2px');
          expect(style.outlineOffset).to.equal('2px');
        });
        if (name === 'site-standard') {
          cy.get('.site-flow').should('have.css', 'background-color', 'rgba(0, 0, 0, 0)');
          cy.contains('.flow-out .flow-end', en.site.states.off).should('be.visible');
          cy.contains('.flow-out .flow-side-head', en.site.allWell).should('not.exist');
        }
        cy.screenshot(`${name}.built-${String(width)}x${String(height)}-${theme}`, { capture: 'viewport', overwrite: true });
      }
    }
  });
}
