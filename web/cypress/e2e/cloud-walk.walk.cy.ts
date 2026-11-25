// The cloud walk, step by step on the real engine (cypress.cloud-walk.config.ts). One test per
// step, in order on one page; each ends with a viewport screenshot NN-step.png. A step that fails
// is recorded with its cause and the walk goes on where it can. EXAMPLE names only.

interface Made {
  readonly url: string;
  readonly code: string;
  readonly broker: { readonly port: number; readonly user: string; readonly password: string };
  readonly database: { readonly host: string; readonly port: number; readonly name: string };
}

const exact = (text: string) => new RegExp(`^\\s*${text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\s*$`);
const press = (text: string) => { cy.contains('button, a', exact(text)).filter(':visible').first().click(); };
const see = (text: string | RegExp, seconds = 20) => { cy.contains(text, { timeout: seconds * 1000 }).should('be.visible'); };
const label = (text: string, value: string, secret = false) => {
  cy.contains('label', exact(text)).invoke('attr', 'for').then((id) => {
    cy.get(`#${String(id)}`).clear().type(value, { log: !secret });
  });
};
const fill = (selector: string, value: string, secret = false) => { cy.get(selector).clear().type(value, { log: !secret, parseSpecialCharSequences: false }); };

let world: Made | null = null;
const made = (): Made => {
  if (world === null) { throw new Error('the world did not start'); }
  return world;
};

const STEPS: readonly (readonly [string, () => void])[] = [
  ['01-first-run-admin', () => {
    cy.task<Made>('freshWorld', null, { timeout: 180000 }).then((w) => { world = w; });
    cy.visit('/#/');
    see('Make the first admin');
    cy.then(() => { label('One-time code', made().code); });
    label('Your name', 'Example Admin');
    label('Password', 'example correct horse battery', true);
    press('Next');
    see('Save your recovery key');
  }],
  ['02-first-run-recovery-key', () => {
    cy.contains('label', 'I have stored it somewhere safe').click();
    press('Next');
    see('Set up your first site');
  }],
  ['03-setup-site-name', () => {
    press('Set up a site');
    label('Site name', 'Example Plant');
    press('Next: Schema');
    see('2 / 6 · Schema');
  }],
  ['04-setup-schema-isa95', () => {
    cy.contains(exact('ISA-95')).click();
    press('Next: Sources');
    see('3 / 6 · Sources');
  }],
  ['05-source-mqtt-added', () => {
    cy.get('button[aria-label^="Add MQTT and Sparkplug B"]').first().click();
    fill('#new-in-host', '127.0.0.1');
    cy.then(() => { fill('#new-in-port', String(made().broker.port)); });
    cy.get('#new-in-tls').select('No');
    cy.then(() => {
      fill('#new-in-username', made().broker.user);
      fill('#new-in-password', made().broker.password, true);
    });
    fill('#new-in-topics', 'spBv1.0/Group/#');
    press('Add to site');
    see('Not tested');
  }],
  ['06-source-browse-all-points', () => {
    // The source list re-renders while the draft is read again: Edit until its panel is open.
    const open = (tries: number): void => {
      cy.get('button[aria-label="Edit mqtt-1"]').first().should('be.visible').click();
      cy.wait(1500);
      cy.get('body').then((body) => {
        const shown = body.find('button').filter((_, e) => exact('Choose points').test(e.textContent)).length > 0;
        if (!shown && tries > 1) { open(tries - 1); }
      });
    };
    open(4);
    cy.contains('button', exact('Choose points'), { timeout: 30000 }).should('be.visible').click();
    see('Group/SiteA/PLC1/AREA3/DEV1/PV', 60);
    cy.get('input[type="checkbox"][aria-label^="Read "]').check({ force: true });
    press('Use the chosen points');
    cy.contains('button', exact('Use the chosen points')).should('be.disabled');
    cy.contains('button', exact('Choose points')).scrollIntoView();
  }],
  ['07-source-test', () => {
    press('Test');
    see('readings the test of mqtt-1 read', 60);
  }],
  ['08-setup-tag-names', () => {
    press('Next: Tag names');
    see('Tag names');
  }],
  ['09-output-postgres-added', () => {
    press('Next: Outputs');
    see('5 / 6 · Outputs');
    cy.get('button[aria-label^="Add Postgres"]').first().click();
    cy.then(() => {
      fill('#new-out-host', made().database.host);
      fill('#new-out-port', String(made().database.port));
      fill('#new-out-database', made().database.name);
    });
    cy.get('#new-out-tls').select('Explicit plaintext fixture');
    press('Check settings');
    see('Settings checked', 60);
  }],
  ['10-sign', () => {
    press('Next: Check and sign');
    see('6 / 6 · Check and sign');
    press('Sign and start');
    see('sources and outputs are applied', 60);
  }],
  ['11-site-in-values', () => {
    cy.visit('/#/site?tab=in');
    see('Readings so far', 60);
    see('Group/SiteA/PLC1/AREA3/DEV1/PV', 60);
  }],
  ['12-site-tags-proposed-levels', () => {
    cy.visit('/#/site?tab=tags');
    see('Your naming pattern', 60);
    cy.wait(3000);
    // The engine proposes a level for at least one position (not only Ignore).
    cy.get('#position-1 option').then((options) => {
      cy.task('log', `levels offered: ${JSON.stringify(options.toArray().map((o) => o.textContent))}`);
    });
    cy.get('select.position-role').then((selects) => {
      const roles = selects.toArray().map((e) => String(Cypress.$(e).val()));
      cy.task('log', `positions: ${JSON.stringify(roles)}`);
      expect(roles.filter((r) => r !== '').length, 'positions with a proposed level').to.be.greaterThan(0);
    });
  }],
  ['13-site-tags-placed', () => {
    // Proposed or not, the walk names the positions as a person would: AREA3 is an area, DEV1 a
    // machine (equipment), PV a signal.
    cy.get('#position-1').select('Area');
    cy.get('#position-2').select('Equipment');
    cy.get('#position-3').select('Signal');
    cy.contains('button', /^\s*Place all \d+\s*$/).should('not.be.disabled').click();
    // The page says how placing went: "N tags placed.", or why not. Refused with a signal
    // position, it is tried once more with that position ignored (said in the log).
    cy.get('.said', { timeout: 60000 }).should(($s) => { expect($s.text().trim()).to.not.equal(''); }).then(($s) => {
      cy.task('log', `placing (Area, Equipment, Signal) said: ${$s.text().trim()}`);
      if ($s.text().includes('placed.')) { return; }
      cy.get('#position-3').select('Ignore');
      cy.contains('button', /^\s*Place all \d+\s*$/).should('not.be.disabled').click();
      cy.get('.said', { timeout: 60000 }).should(($t) => { expect($t.text().trim()).to.not.equal(''); }).then(($t) => {
        cy.task('log', `placing (Area, Equipment, Ignore) said: ${$t.text().trim()}`);
        cy.wrap($t).scrollIntoView();
        expect($t.text()).to.match(/placed\./);
      });
    });
  }],
  ['14-model-names-proposals', () => {
    cy.visit('/#/model?tab=naming');
    see('Tags Kyubi is not sure of', 60);
    cy.wait(2000);
    cy.get('body').then((body) => {
      const rows = body.find('tr').filter((_, e) => /AREA\d/.test(e.textContent));
      const proposed = rows.filter((_, e) => !e.textContent.includes('No proposal'));
      cy.task('log', `names: ${String(rows.length)} rows, ${String(proposed.length)} with a proposal`);
      expect(proposed.length, 'tags with a proposed name').to.be.greaterThan(0);
    });
  }],
  ['15-model-names-confirmed', () => {
    cy.get('body').then((body) => {
      const buttons = body.find('button').filter((_, e) => /^\s*(Confirm|Accept|Yes)/.test(e.textContent));
      cy.task('log', `confirm buttons: ${String(buttons.length)}`);
      expect(buttons.length, 'a proposal to confirm').to.be.greaterThan(0);
      cy.wrap(buttons.first()).click();
    });
    cy.wait(3000);
  }],
  ['16-model-plant-machines', () => {
    cy.visit('/#/model?tab=plant');
    cy.wait(3000);
    cy.contains(/[1-9]\d* machines? in/, { timeout: 60000 }).should('be.visible');
  }],
  ['17-site-out-delivered', () => {
    cy.visit('/#/site?tab=out');
    see('Confirmed up to', 60);
    cy.contains('Confirmed up to').parent().should('contain.text', 'record');
  }],
  ['18-postgres-typed-rows', () => {
    cy.task<string>('psql', "SELECT string_agg(table_name, ',' ORDER BY table_name) FROM information_schema.tables WHERE table_schema = current_schema()").then((tables) => {
      cy.task('log', `tables: ${tables.trim()}`);
      expect(tables.trim(), 'tables the output made').to.not.equal('');
    });
    cy.task<string>('psql', "SELECT table_name || '.' || column_name || ':' || data_type FROM information_schema.columns WHERE table_schema = current_schema() AND (column_name LIKE 'value%' OR column_name LIKE '%point%') ORDER BY 1").then((cols) => {
      cy.task('log', `value columns: ${cols.trim().split('\n').join(' ')}`);
    });
    cy.task<string>('psql', "SELECT t.table_name || '=' || (xpath('/row/c/text()', query_to_xml(format('select count(*) as c from %I', t.table_name), false, true, '')))[1]::text FROM information_schema.tables t WHERE t.table_schema = current_schema() AND t.table_type = 'BASE TABLE' ORDER BY 1").then((counts) => {
      cy.task('log', `rows: ${counts.trim().split('\n').join(' ')}`);
    });
    // The readable readings: a typed number per point, with its time.
    cy.task<string>('psql', "SELECT table_name FROM information_schema.columns WHERE table_schema = current_schema() AND column_name = 'value_f64' LIMIT 1").then((table) => {
      expect(table.trim(), 'a table with typed values (value_f64)').to.not.equal('');
      cy.task<string>('psql', `SELECT count(*) FROM ${table.trim()} WHERE value_f64 IS NOT NULL`).then((n) => {
        cy.task('log', `typed rows in ${table.trim()}: ${n.trim()}`);
        expect(Number(n.trim()), 'rows with a typed value').to.be.greaterThan(0);
      });
    });
  }],
];

describe('the cloud walk: a fresh box to typed rows in PostgreSQL', () => {
  afterEach(function record() {
    const test = this.currentTest;
    const name = test?.title ?? 'unknown';
    cy.screenshot(name, { capture: 'viewport', overwrite: true });
    if (test?.state === 'failed') {
      cy.task<string>('engineLog').then((log) => { cy.task('log', `engine log at ${name}:\n${log.split('\n').slice(-25).join('\n')}`); });
    }
    cy.task('record', { step: name, state: test?.state ?? 'unknown', error: test?.err?.message ?? '' });
  });
  STEPS.forEach(([name, walk]) => {
    it(name, () => { cy.task('log', name); walk(); });
  });
});
