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
    cy.get('button[aria-label="Edit mqtt-1"]').first().click();
    press('Choose points');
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
    // What is written stays at its default here (readings and evidence); the plant model is
    // chosen later, after the model is confirmed (step 17), as on the real plant.
    press('Check settings');
    // Checked, or refused: then the output's panel says why (recorded in the log).
    cy.contains(/Settings checked|Did not answer/, { timeout: 60000 }).should('be.visible').then(($said: JQuery) => {
      if (!$said.text().includes('Did not answer')) { return; }
      cy.get('button[aria-label="Edit postgres-1"]').first().click();
      cy.wait(1500);
      cy.get('main').then(($main) => {
        const why = $main.find('[role="alert"], .field-problem, .cause, .help').toArray().map((e) => e.textContent.trim()).filter((t) => t !== '');
        cy.task('log', `postgres-1 check refused: ${JSON.stringify(why).slice(0, 1500)}`);
      });
    });
    see('Settings checked', 5);
  }],
  ['10-sign', () => {
    press('Next: Check and sign');
    see('6 / 6 · Check and sign');
    // The person says they reviewed this exact draft revision before signing it.
    cy.contains('label', 'I reviewed this draft revision').click();
    press('Sign and start');
    see('sources and outputs are applied', 60);
  }],
  ['11-site-in-values', () => {
    cy.visit('/#/site?tab=in');
    see('Readings so far', 60);
    see('Group/SiteA/PLC1/AREA3/DEV1/PV', 60);
    // Readings per second: about ten arrive each second, so the rate is above zero once a whole
    // second has passed (said in the log at once and 15 s later).
    const rateRow = () => cy.contains('dt, .label, span', /^\s*Readings per second\s*$/).parent();
    rateRow().invoke('text').then((text) => { cy.task('log', `readings per second at once: ${text}`); });
    cy.wait(15000);
    rateRow().invoke('text').should((text) => {
      // About ten a second arrive: the rate says so (not the readings spread over the window).
      expect(Number(/([\d.]+)\s*\/s/.exec(text)?.[1] ?? '0'), 'readings per second').to.be.greaterThan(5);
    }).then((text) => { cy.task('log', `readings per second after 15 s: ${text}`); });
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
    // The page says how placing went: "N tags placed." (it may say 0 for a moment while the list
    // is read again), or why not.
    cy.get('.said', { timeout: 60000 }).should(($s) => { expect($s.text()).to.match(/[1-9]\d* tags? placed\.|cannot|not /); }).then(($s) => {
      cy.task('log', `placing said: ${$s.text().trim()}`);
      cy.wrap($s).scrollIntoView();
      expect($s.text()).to.match(/[1-9]\d* tags? placed\./);
    });
  }],
  ['14-model-names-proposals', () => {
    cy.visit('/#/model?tab=naming');
    see('Tags Kyubi is not sure of', 60);
    cy.wait(2000);
    cy.get('body').then((body) => {
      const rows = body.find('tr').filter((_, e) => /AREA\d/.test(e.textContent));
      // Each tag Kyubi is not sure of has a proposal, or says why not: a name its own check
      // would refuse (a two-part name has no machine part) is not proposed, it says it is not
      // complete. Never "nothing to go on".
      const proposed = rows.filter((_, e) => !e.textContent.includes('No proposal'));
      const incomplete = rows.filter((_, e) => e.textContent.includes('the name is not complete'));
      cy.task('log', `names: ${String(rows.length)} rows, ${String(proposed.length)} with a proposal, ${String(incomplete.length)} not complete`);
      expect(rows.length, 'tags Kyubi is not sure of').to.be.greaterThan(0);
      expect(proposed.length + incomplete.length, 'tags with a proposal or the reason there is none').to.equal(rows.length);
    });
  }],
  ['15-model-names-confirmed', () => {
    // A sure proposal is confirmed as it stands; one Kyubi is less sure of is opened (Correct)
    // with its proposal filled in and confirmed with those values, as a person would.
    cy.get('body').then((body) => {
      const sure = body.find('button').filter((_, e) => /^\s*Confirm\b/.test(e.textContent));
      if (sure.length > 0) {
        cy.task('log', 'names: confirmed as proposed');
        cy.wrap(sure.first()).click();
        return;
      }
      cy.contains('button', exact('Correct')).first().click();
      cy.contains('button', exact('Confirm with these values'), { timeout: 20000 }).click();
      cy.get('[role="dialog"], dialog').contains('button', exact('Confirm')).click();
      cy.task('log', 'names: opened with the proposal, confirmed with these values');
    });
    // Refused for a level the proposal left empty: a person gives it and confirms again.
    cy.wait(3000);
    cy.get('body').then((body) => {
      // The refusal, in either wording the engine has used.
      const missing = /Missing: `([a-z_]+)`: required value is empty|A level every tag needs is empty/.exec(body.text());
      if (missing === null) { return; }
      cy.task('log', `names: the proposal was refused (${missing[0]}); a person gives the equipment`);
      // The correction form closes with the refusal: open it again.
      if (!body.find('button').toArray().some((e) => exact('Confirm with these values').test(e.textContent))) {
        cy.contains('button', exact('Correct')).first().click();
      }
      // The correction form is the one holding "Confirm with these values": its Equipment field.
      cy.contains('button', exact('Confirm with these values')).closest('form, .correction, section, div:has(> button)').parents().filter((_, e) => e.querySelector('label') !== null).first().within(() => {
        cy.contains('label', /^\s*Equipment\s*$/).invoke('attr', 'for').then((id) => {
          cy.get(`[id="${String(id)}"]`).clear().type('pH vessel');
          cy.get(`[id="${String(id)}"]`).should('have.value', 'pH vessel');
        });
        // And what kind of machine it is: the plant model keeps a view per kind.
        cy.root().then((form) => {
          const label = form.find('label').filter((_, e) => /^\s*Machine type\s*$/.test(e.textContent));
          if (label.length === 0) { cy.task('log', 'names: the correction form has no Machine type'); return; }
          cy.get(`[id="${String(label.attr('for'))}"]`).clear().type('vessel');
        });
      });
      cy.contains('button', exact('Confirm with these values')).click();
      cy.get('[role="dialog"], dialog').contains('button', exact('Confirm')).click();
    });
    cy.contains(/Names \(0 to confirm\)|^\s*Names\s*$|Kyubi is sure of every tag/, { timeout: 60000 }).should('be.visible');
  }],
  ['16-model-plant-machines', () => {
    cy.visit('/#/model?tab=plant');
    cy.wait(3000);
    cy.contains(/[1-9]\d* machines? in/, { timeout: 60000 }).should('be.visible');
  }],
  ['17-output-switched-to-plant-model', () => {
    // The model is signed and confirmed; now the output is switched to write it too, through
    // set-up: Edit the output, What is written, Check settings, sign again.
    cy.visit('/#/setup?step=outputs');
    see('5 / 6 · Outputs', 60);
    cy.get('button[aria-label="Edit postgres-1"]').first().click();
    cy.get('#postgres-1-layout').select('Readings, evidence and the plant model');
    press('Check settings');
    see(/Settings checked|Settings valid at/, 60);
    press('Next: Check and sign');
    see('6 / 6 · Check and sign');
    // Replacing what runs asks the person to say they reviewed this revision.
    cy.contains('label', 'I reviewed this draft revision').click();
    press('Sign and start');
    // Applied: the review box is gone and the page leads to the site.
    cy.contains('button, a', exact('See the site'), { timeout: 60000 }).should('be.visible');
    cy.contains('label', 'I reviewed this draft revision').should('not.exist');
  }],
  ['18-site-out-delivered', () => {
    cy.visit('/#/site?tab=out');
    see('Confirmed up to', 60);
    cy.contains('Confirmed up to').parent().should('contain.text', 'record');
  }],
  ['19-postgres-typed-rows', () => {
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
      // The readable rows carry the site's signed name, and the box's id in its own column.
      cy.task<string>('psql', `SELECT coalesce(site, '-') || '|' || coalesce(box, '-') || '|' || count(*) FROM ${table.trim()} WHERE value_f64 IS NOT NULL GROUP BY site, box ORDER BY 1`).then((sites) => {
        cy.task('log', `site|box|rows: ${sites.trim().split('\n').join(' ')}`);
        expect(sites.trim().split('\n').map((l) => l.split('|')[0]), 'the site column').to.deep.equal(['Example Plant']);
        expect(sites.trim().split('|')[1], 'the box column').to.equal('example-edge');
      });
    });
  }],
  ['20-postgres-plant-model', () => {
    // The plant model in PostgreSQL: a current table per entity, the point register, a view per
    // kind, the FOREIGN KEYs between them, and the placed machines and areas as current assets.
    // Every query and its answer is kept beside the screenshots.
    // The switch replays the log into the new layout: wait (bounded) for the current assets.
    const filled = (tries: number): void => {
      cy.task<string>('psql', "SELECT coalesce(sum((xpath('/row/c/text()', query_to_xml(format('select count(*) as c from %I', table_name), false, true, '')))[1]::text::int), 0) FROM information_schema.tables WHERE table_schema = current_schema() AND table_name LIKE 'kyubi\\_evidence\\_current\\_asset\\_%'").then((n) => {
        if (Number(n.trim()) > 0 || tries <= 1) { return; }
        cy.wait(2000);
        filled(tries - 1);
      });
    };
    filled(45);
    const record: string[] = [];
    const ask = (title: string, sql: string) => cy.task<string>('psql', sql).then((out) => {
      record.push(`-- ${title}`, sql, out.trim() === '' ? '(no rows)' : out.trim(), '');
      return out.trim();
    });
    const tables = (like: string, kind = 'BASE TABLE') => `SELECT table_name FROM information_schema.tables WHERE table_schema = current_schema() AND table_type = '${kind}' AND table_name LIKE '${like}' ORDER BY 1`;
    ask('current tables, one per entity', tables('kyubi\\_evidence\\_current\\_%')).then((current) => {
      for (const entity of ['asset', 'part', 'point']) {
        expect(current, `a current ${entity} table`).to.match(new RegExp(`_current_${entity}_`));
      }
    });
    ask('the point register', "SELECT count(*) FROM kyubi_evidence_point_register").then((n) => {
      expect(Number(n), 'channels in the point register').to.be.greaterThan(0);
    });
    ask('the point register rows', 'SELECT * FROM kyubi_evidence_point_register ORDER BY 1, 2 LIMIT 10');
    ask('views per kind', tables('kyubi\\_evidence\\_kind\\_%', 'VIEW')).then((views) => {
      expect(views, 'a view per kind').to.not.equal('');
      const view = views.split('\n')[0];
      ask(`rows of the kind view ${view}`, `SELECT * FROM ${view} ORDER BY 1, 2 LIMIT 10`);
    });
    ask('FOREIGN KEY constraints', "SELECT conrelid::regclass || ' ' || pg_get_constraintdef(oid) || ' -> ' || confrelid::regclass FROM pg_constraint WHERE contype = 'f' AND connamespace = current_schema()::regnamespace ORDER BY 1").then((keys) => {
      const lines = keys.split('\n');
      const refers = (from: RegExp, column: string, to: RegExp) => lines.some((l) => from.test(l.split(' ')[0]) && l.includes(`(${column}`) && to.test(l.split(' -> ')[1] ?? ''));
      expect(refers(/_current_point_/, 'log, asset', /_current_asset_/) || refers(/_current_point_/, 'asset', /_current_asset_/), 'point -> asset').to.equal(true);
      expect(lines.filter((l) => l.split(' ')[0].includes('_current_part_') && (l.split(' -> ')[1] ?? '').includes('_current_asset_')).length, 'part parent and child -> asset').to.equal(2);
      expect(lines.some((l) => l.split(' ')[0].endsWith("_context_readings") && (l.split(' -> ')[1] ?? '').endsWith("_point_register")), 'readings -> point register').to.equal(true);
    });
    ask('current asset table', tables('kyubi\\_evidence\\_current\\_asset\\_%')).then((asset) => {
      const table = asset.split('\n')[0];
      ask(`placed machines and areas in ${table}`, `SELECT level || '|' || coalesce(kind, '-') || '|' || label FROM ${table} ORDER BY 1`).then((rows) => {
        const levels = rows.split('\n').map((r) => r.split('|')[0]);
        cy.task('log', `current assets: ${rows.split('\n').join(' ')}`);
        expect(levels, 'an area').to.include('area');
        expect(levels.filter((l) => l !== 'area' && l !== 'site').length, 'machines').to.be.greaterThan(0);
      });
    });
    cy.then(() => cy.task('save', { name: '20-postgres-plant-model.txt', text: `${record.join('\n')}\n` }));
    cy.visit('/#/model?tab=plant');
    cy.contains(/[1-9]\d* machines? in/, { timeout: 60000 }).should('be.visible');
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
