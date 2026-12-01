// PROTOTYPE (main-work/setup-prototype): set-up's Plant knowledge step and Connect a system, in
// the real Set-up screen. The disposable Rust fake answers everything it has (the draft, the
// steps, the sources); the two new views have no engine operation yet, so this spec's fake answers
// them from cypress/fixtures/prototype. Each state is captured at 1366x768, light, into
// docs/designs/v27/prototype for the owner.
import { en } from '../../src/strings/en';
import { at, knownDraft, login } from '../support/disposable';

const k = en.setup.knowledge;
const c = en.setup.connect;
type View = Record<string, unknown>;
interface ConnectFixture {
  readonly categories: unknown[];
  readonly transports: unknown[];
  readonly profiles: unknown[];
  readonly fields: Record<string, unknown[]>;
  readonly reached: Record<string, unknown>;
  readonly links: unknown[];
  readonly tables: unknown;
  readonly dry_run: Record<string, unknown>;
}

const fixtures: Record<string, View> = {};
let connectFixture: ConnectFixture | null = null;
let knowledge = 'knowledge-empty';
const connected = new Set<string>();

/** The view the fake answers for one Connect a system question. */
function connectView(query: { readonly transport?: string | null }): View {
  if (connectFixture === null) { throw new Error('connect fixture not loaded'); }
  const f = connectFixture;
  const transport = query.transport ?? null;
  const kind = transport === 'sql' ? 'sql' : 'rest';
  return {
    categories: f.categories,
    transports: f.transports,
    profiles: transport === null ? [] : f.profiles,
    fields: transport === null ? [] : f.fields[transport] ?? [],
    stores: transport === 'sql',
    reached: transport !== null && connected.has(transport) ? f.reached[kind] ?? null : null,
    links: transport === 'sql' ? [] : f.links,
    tables: transport === 'sql' ? f.tables : null,
    dry_run: f.dry_run[kind] ?? null,
    digest: `connect-${String(transport)}-${String(connected.size)}`,
  };
}

let lastTransport: string | null = null;
function serve() {
  cy.intercept('POST', '/v1/look', (req) => {
    const operation = at(req.body, 'operation');
    const transport = at(req.body, 'transport');
    if (operation === 'plant_knowledge') { req.reply(fixtures[knowledge] ?? {}); return; }
    if (operation === 'connect_system') { lastTransport = typeof transport === 'string' ? transport : null; req.reply(connectView({ transport: lastTransport })); return; }
    req.continue();
  });
  cy.intercept('POST', '/v1/documents/upload', (req) => {
    knowledge = 'knowledge-reading';
    req.reply({ version: 'v1', name: String(at(req.body, 'name')), kind: 'DEXPI', known: true });
  });
  cy.intercept('POST', '/v1/set-up/knowledge', (req) => {
    const change = at(req.body, 'change');
    knowledge = change === 'no_documents' || change === 'describe' ? 'knowledge-words' : change === 'confirm_machines' ? 'knowledge-confirmed' : knowledge;
    req.reply(fixtures[knowledge] ?? {});
  });
  cy.intercept('POST', '/v1/set-up/connect', (req) => {
    if (at(req.body, 'change') === 'connect' && lastTransport !== null) { connected.add(lastTransport); }
    req.reply(connectView({ transport: lastTransport }));
  });
}

/** Signed in on `path` in the light theme, with this spec's fake answering the new views. */
function open(path: string) {
  serve();
  login(path);
  cy.window().then((win) => { win.localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme: 'light', askOpen: false, dismissedFaults: [] })); });
  cy.reload();
  cy.get('html').should('have.attr', 'data-theme', 'light');
}

/** Picks how the system speaks: the transport cards only (a category can share a word). */
function speaks(title: string) {
  cy.contains('legend', c.transport).parent().within(() => { cy.contains('.choice-card', title).click(); });
}

function capture(design: string, state: string) {
  cy.document().then((doc) => doc.fonts.ready);
  // 1366 wide; as tall as the page so the whole state is one picture (a full-page capture repeats
  // the still frame on every scrolled part). The page is set back to 1366x768 after.
  cy.document().then((doc) => {
    // The view scrolls inside the frame: its whole height, from where it starts, plus its padding.
    const view = doc.querySelector('main#view');
    const tall = view === null ? 0 : view.getBoundingClientRect().top + view.scrollHeight;
    cy.viewport(1366, Math.ceil(Math.max(768, doc.documentElement.scrollHeight, tall)));
  });
  cy.wait(300);
  cy.screenshot(`${design}.built-${state}-1366x768-light`, { capture: 'viewport', overwrite: true });
  cy.viewport(1366, 768);
}

before(() => {
  for (const name of ['knowledge-empty', 'knowledge-reading', 'knowledge-confirmed', 'knowledge-words']) {
    cy.fixture(`prototype/${name}.json`).then((v: View) => { fixtures[name] = v; });
  }
  cy.fixture('prototype/connect.json').then((v: ConnectFixture) => { connectFixture = v; });
});

beforeEach(() => {
  cy.viewport(1366, 768);
  knownDraft();
});

describe('Plant knowledge (prototype)', () => {
  it('walks empty, a file read, machines confirmed, and the no-documents path', () => {
    knowledge = 'knowledge-empty';
    open('/#/setup?step=knowledge');
    cy.contains('.step-title', `3 / 7 · ${en.setup.step.knowledge}`).should('be.visible');
    cy.contains(k.lead).should('be.visible');
    cy.contains('dt', 'PLC programs').should('be.visible');
    capture('prototype-plant-knowledge', 'empty');

    // A file chosen goes through the one upload; the step then shows what it read.
    cy.get(`input[type=file][aria-label="${k.choose}"]`).first().selectFile({ contents: Cypress.Buffer.from('<PlantModel/>'), fileName: 'PID-210-pumping.xml' }, { force: true });
    cy.contains(k.found(27)).should('be.visible');
    cy.contains('td', 'LINE-B-program.zap17').closest('tr').should('have.attr', 'data-tone', 'warn');
    cy.contains('button', k.confirmMachines(25)).should('be.visible');
    capture('prototype-plant-knowledge', 'reading');

    cy.contains('button', k.confirmMachines(25)).click();
    cy.contains(k.soFar).should('be.visible');
    cy.contains('summary', k.notReadFiles(2)).click();
    cy.contains('area-A3-scan.pdf').should('be.visible');
    capture('prototype-plant-knowledge', 'confirmed');
  });

  it('builds from words and tags when there are no documents', () => {
    knowledge = 'knowledge-empty';
    open('/#/setup?step=knowledge');
    cy.contains('button', k.noDocs).click();
    cy.contains(k.proposed(4)).should('be.visible');
    cy.get('#plant-words').type('Line 2 has three pumps feeding tank T1. VSD-1 drives P-101.');
    cy.contains('button', k.confirmParts(3)).should('be.visible');
    capture('prototype-plant-knowledge', 'words');
  });
});

describe('Connect a system (prototype)', () => {
  it('opens from Add in Sources', () => {
    open('/#/setup?step=sources');
    cy.contains('a', c.open).scrollIntoView({ offset: { top: -120, left: 0 } });
    cy.contains('a', c.open).should('be.visible');
    capture('prototype-connect', 'entry');
    cy.contains('a', c.open).click();
    cy.contains('legend', c.category).should('be.visible');
  });

  it('asks the kind of system, how it speaks and its profile; the fields follow the transport', () => {
    connected.clear();
    open('/#/setup?step=sources&connect=kind');
    cy.contains('.choice-card', 'CMMS').click();
    speaks('REST');
    cy.contains('.choice-card', 'Generic').click();
    cy.contains('label', 'Base address').should('be.visible');
    cy.contains('button', c.connectButton).click();
    cy.contains('dt', c.found).should('be.visible');
    capture('prototype-connect', 'kind-rest');
    for (const [id, title, field] of [['graphql', 'GraphQL', 'Endpoint'], ['grpc', 'gRPC', 'Find services by'], ['websocket', 'WebSocket', 'Subscribe to'], ['polling', 'Polling', 'Request'], ['sql', 'SQL', 'Database']] as const) {
      speaks(title);
      cy.contains('label', field).should('be.visible');
      capture('prototype-connect', `kind-${id}`);
    }
  });

  it('maps both ways with evidence, tries a dry run, then goes to Check and sign', () => {
    connected.clear();
    open('/#/setup?step=sources&connect=kind&category=cmms&transport=rest&profile=generic');
    cy.contains('button', c.connectButton).click();
    cy.contains('button', c.nextMap).click();
    cy.contains(c.counts(7, 3, 3)).should('be.visible');
    cy.contains('td', 'M-101').closest('tr').should('have.attr', 'data-tone', 'warn');
    capture('prototype-connect', 'map-links');
    cy.contains('button', c.nextTry).click();
    cy.contains('Work order Kyubi would create').should('be.visible');
    cy.contains('td', 'failure_code').closest('tr').should('have.attr', 'data-tone', 'warn');
    capture('prototype-connect', 'try-out');
    cy.contains('button', c.nextSign).click();
    cy.location('hash').should('not.contain', 'connect=');
  });

  it('for a database: Kyubi creates the tables, or your tables with type checks', () => {
    connected.clear();
    open('/#/setup?step=sources&connect=kind&category=historian&transport=sql&profile=generic');
    cy.contains('button', c.connectButton).click();
    cy.contains('button', c.nextMap).click();
    cy.contains('legend', c.tablesQuestion).should('be.visible');
    cy.contains('.choice-card', c.letCreate).click();
    cy.contains('td', 'signal_id').should('be.visible');
    capture('prototype-connect', 'map-tables-create');
    cy.contains('.choice-card', c.useExisting).click();
    cy.contains(c.fitCounts(3, 3)).should('be.visible');
    cy.contains('button', c.nextTry).should('be.disabled');
    capture('prototype-connect', 'map-tables-existing');
    cy.contains('.choice-card', c.letCreate).click();
    cy.contains('button', c.nextTry).click();
    cy.contains('Rows Kyubi would write').should('be.visible');
    capture('prototype-connect', 'try-sql');
  });
});
