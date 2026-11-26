// The built screenshots beside the v27 designs, made again from the web app as it is (owner
// 2026-11-22: "regenerate all built screenshots"). Run against the simulated front door:
//   KYUBI_FRONT_DOOR_TOKEN=try-it-token-1234567890 cargo run -p kyubi-front-door --features test-support --example front_door 127.0.0.1:9471
//   node tools/screens/shoot.mjs [name-filter]
// Views the simulator does not serve (rules, Ask drafts, a set-up draft, the first run) are
// answered from web/src/api/contract.json, the engine's own sample of every view.
import { createRequire } from 'node:module';
import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import { layoutProblems, longTextProblems, lengthened } from './layout.mjs';

// Playwright as installed on the machine (a global install resolves through require only).
const { chromium } = createRequire(import.meta.url)('playwright');
const ROOT = join(import.meta.dirname, '..', '..');
const BASE = process.env.KYUBI_SHOTS_BASE ?? 'http://127.0.0.1:9471';
const TOKEN = process.env.KYUBI_FRONT_DOOR_TOKEN ?? 'try-it-token-1234567890';
const contract = JSON.parse(readFileSync(join(ROOT, 'web/src/api/contract.json'), 'utf8'));
const V27 = join(ROOT, 'docs/designs/v27');
const SIZES = [[1280, 720], [1366, 768]];
const THEMES = ['light', 'dark'];

/** Answers for views the simulator does not serve, by look operation. */
const minutesAgo = (n) => Date.now() - n * 60_000;
const looks = {
  rules: { ...contract.rules, items: contract.rules.items.map((r) => ({ ...r, since_ms: r.since_ms === null ? null : minutesAgo(6) })) },
  rule: { ...contract.rule, asked: { ...contract.rule.asked, at_ms: minutesAgo(60 * 24 * 5) } },
  learning: contract.learning,
};
/** The REAL bundled catalogue the installer ships: every card.toml under connectors (owner
 * 2026-11-22: "the owner can't see the adapters"), with its own title, icon, tags and the group its
 * first tag names (Plant, Business, Output). Scan packages are not offered as connections. */
const GROUPS = { Plant: 'plant', Business: 'business', Output: 'out' };
function card(id) {
  const text = readFileSync(join(ROOT, 'connectors', id, 'card.toml'), 'utf8');
  const list = (key) => [...(text.match(new RegExp(`^${key} = \\[(.*)\\]`, 'm'))?.[1] ?? '').matchAll(/"([^"]*)"/g)].map((m) => m[1]);
  const one = (key) => text.match(new RegExp(`^${key} = "([^"]*)"`, 'm'))?.[1] ?? '';
  const tags = list('tags');
  const group = GROUPS[tags[0]];
  if (group === undefined) { return null; }
  const suggested = list('suggested_for').includes('everything');
  return { id, title: one('title') || id, version: '0.3.0', group, description: one('description'), icon: list('icon'), tags, ticked: suggested, installed: false, suggested };
}
const catalogue = readdirSync(join(ROOT, 'connectors'))
  .filter((d) => existsSync(join(ROOT, 'connectors', d, 'card.toml')))
  .sort()
  .map(card)
  .filter((c) => c !== null);
const packages = { ...contract.packages, installing: false, last: [], bundled: catalogue.map(({ ticked: _t, ...c }) => c) };
/** Set while a Sources or Outputs shot is taken: the box's installed adapters are the real bundled
 * cards (In for Sources, Out for Outputs), each with the simulator's own set-up form shape. */
let realCatalogue = false;
/** Set for the long-text pass: every free-text value the engine answers is 500 characters. */
let longText = false;
const claude = { ...contract.ask_setup, provider: 'claude', ready: true, reason: null, key_stored: true };

async function stub(page, { ask = false } = {}) {
  await page.route('**/v1/look', async (route) => {
    const body = route.request().postDataJSON() ?? {};
    if (ask && body.operation === 'ask_setup') { return route.fulfill({ json: claude }); }
    if (body.operation === 'packages') { return route.fulfill({ json: packages }); }
    if (realCatalogue && body.operation === 'setup_choices') {
      const served = await (await route.fetch()).json();
      const shape = served.adapters[0];
      const adapters = catalogue.map((c) => ({
        direction: c.group === 'out' ? 'out' : 'in', id: c.id, version: c.version,
        setup: { ...shape.setup, id: c.id, label: c.title, description: c.description },
        presentation: { icon: c.icon, tags: c.tags },
      }));
      return route.fulfill({ json: { ...served, adapters } });
    }
    const sample = looks[body.operation];
    const real = await route.fetch();
    if (real.status() < 400 || sample === undefined) {
      if (!longText || real.status() >= 400) { return route.fulfill({ response: real }); }
      return route.fulfill({ json: lengthened(await real.json()) });
    }
    return route.fulfill({ json: longText ? lengthened(sample) : sample });
  });
}

async function signIn(page, theme) {
  await page.goto(`${BASE}/#/`);
  await page.fill('input', TOKEN);
  await page.click('button[type=submit]');
  await page.waitForSelector('nav[aria-label="Main"]');
  await page.evaluate((t) => localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme: t, askOpen: false, dismissedFault: null })), theme);
}

async function open(page, route, ask = false) {
  await page.goto(`${BASE}/${route}`);
  await page.evaluate((a) => {
    const prefs = JSON.parse(localStorage.getItem('kyubi.viewer.preferences.v1') ?? '{}');
    localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ ...prefs, askOpen: a }));
  }, ask);
  await page.reload();
  await page.waitForTimeout(1200);
}

/** Ask drafting a rule on the Rules screen: the sentence sent, the engine's draft shown. */
async function askRules(page, which) {
  const sentence = contract.ask_drafts[which].sentence;
  await page.route('**/v1/ask/start', (r) => r.fulfill({ json: contract.job }));
  await page.route('**/v1/ask/draft', (r) => r.fulfill({ json: { ...contract.ask_drafts[which], sentence } }));
  await open(page, '#/rules', true);
  await page.fill('#ask-text', sentence);
  await page.locator('#ask-text').press('Enter');
  await page.waitForTimeout(1500);
  await page.unroute('**/v1/ask/start'); await page.unroute('**/v1/ask/draft');
}


/** Walks the set-up wizard from its first step to `target` (its step's own name) as a person does:
 * the EXAMPLE site name, the recommended schema, one source and one output from the simulated
 * adapters, each tested, so every shot shows its own step. */
async function setupAt(page, target) {
  const main = page.locator('main');
  const button = (name) => main.getByRole('button', { name }).first();
  await open(page, '#/setup?step=name');
  const name = page.getByLabel('Site name');
  if (await name.count() > 0 && (await name.inputValue()) === '') { await name.fill('Site A'); }
  for (let tries = 0; tries < 16; tries += 1) {
    // Tag names opens Site › Tags with the step band: its Next goes on.
    if (await page.locator('[aria-current="step"]').count() === 0) {
      if (target === 'Tag names') { break; }
      const onward = page.locator('.step-band').getByRole('link', { name: /^Next/u }).or(page.locator('.step-band').getByRole('button', { name: /^Next/u }));
      if (await onward.count() === 0) { break; }
      await onward.first().click();
      await page.waitForTimeout(2000);
      continue;
    }
    const at = ((await page.locator('[aria-current="step"]').first().textContent()) ?? '').replace(/^\d+/u, '').trim();
    if (at === target) { break; }
    const next = main.getByRole('button', { name: /^Next/u }).last();
    if (await next.count() === 0) { break; }
    if (await next.isDisabled()) {
      if (await button(/^Edit\b/u).count() > 0) {
        await button(/^Edit\b/u).click();
      } else if (await button(/^Add Simulated (reader|sender)/u).count() > 0) {
        await button(/^Add Simulated (reader|sender)/u).click();
        await page.waitForTimeout(600);
        const fresh = main.locator('#new-in, #new-out').first();
        await fresh.fill(at === 'Sources' ? 'press-1' : 'broker-1');
        await button(/Add to site/u).click();
      }
      await page.waitForTimeout(1200);
      await button(/^(Connect(?: again)?|Check settings)$/u).click().catch(() => {});
      await page.waitForTimeout(2500);
      continue;
    }
    await next.click();
    await page.waitForTimeout(2000);
  }
  await page.waitForTimeout(800);
}

/** At Sources or Outputs: the box's installed adapters become the real bundled cards, asked
 * again in place (the step stays where the walk left it), then the flag is put back. */
async function realCards(page) {
  realCatalogue = true;
  await page.evaluate(() => { document.dispatchEvent(new Event('visibilitychange')); window.dispatchEvent(new Event('focus')); });
  await page.waitForTimeout(2500);
  realCatalogue = false;
}

async function clickFirst(page, name) {
  const button = page.locator('main').getByRole('button', { name }).first();
  if (await button.count() > 0) { await button.click(); await page.waitForTimeout(600); }
}

/** 500 signals shaped like the live plant (Sparkplug names, long ones among them), for the
 * readings picture: grouped by origin path, drawn only while on screen. */
function manyReadings() {
  const now = Date.now();
  const kinds = [['MAA', 'waterPressurePV', 'bar', 4.1], ['TAC', 'busVoltage', 'V', 231.4], ['TAC', 'motorCurrent', 'A', 12.8], ['FT', 'flowTotal', 'm³', 8214], ['TT', 'supplyTemperatureAfterTheSecondHeatExchangerOnTheNorthSide', '°C', 61.2]];
  const items = [];
  for (let i = 0; i < 500; i += 1) {
    const [eq, signal, unit, base] = kinds[i % kinds.length];
    const group = `GAA${String(1 + Math.floor(i / 20))}`;
    const parts = ['Burnaby', 'PLC1', group, `${eq}${String(1 + (i % 7))}`, signal];
    const stale = i % 37 === 0;
    items.push({ source: 'plant-broker', address: `spBv1.0/Burnaby/DDATA/PLC1/${group}:${String(i)}`, point: parts.join('/'), meaning: null, value: (base + (i % 9) / 10).toFixed(2), unit, quality: i % 61 === 0 ? 'bad' : 'good', at_ms: now - (stale ? 9 * 60_000 : 1_000), gap: null, unconfirmed: true, parts });
  }
  return { total: items.length, not_tracked: 0, page: { items, next: null } };
}
async function readingsAt(page) {
  const many = manyReadings();
  await page.route('**/v1/look', async (route) => {
    const body = route.request().postDataJSON() ?? {};
    if (body.operation === 'readings') { return route.fulfill({ json: many }); }
    if (body.operation === 'trend') {
      const width = Math.round((body.to_ms - body.from_ms) / body.points);
      return route.fulfill({ json: { series: body.signals.map((signal, n) => ({ signal, width_ms: width, buckets: Array.from({ length: body.points }, (_, k) => { const v = 4 + Math.sin((k + n) / 4) * 0.2 + k * 0.01; return [body.from_ms + k * width, v, v, v, v, 1]; }) })) } });
    }
    return route.fallback();
  });
  await open(page, '#/site?tab=in');
  await page.waitForTimeout(1500);
}

/** One tag confirmed through the front door, as a person does on Model › Names, so the simulator
 * has a machine (once per run: a confirmed tag stays confirmed). */
async function oneMachine(page) {
  const auth = { Authorization: `Bearer ${TOKEN}` };
  const post = async (path, data) => {
    const result = await page.request.post(`${BASE}/v1/${path}`, { headers: auth, data });
    if (!result.ok()) { throw new Error(`Could not prepare the simulated machine: ${path} returned ${result.status()}`); }
    return result.json();
  };
  const machines = () => post('look', { operation: 'machines', after: null, limit: 1 });
  if ((await machines()).total > 0) { return; }
  const unsure = await post('look', { operation: 'unsure', after: null, limit: 20 });
  // A tag with nothing to fix, confirmed as matching a drawing (an evidence kind the view lists).
  const tag = unsure.page.items.find((item) => item.problems.length === 0)?.tag;
  const evidence = unsure.evidence.find((e) => !e.needs_shift)?.id;
  if (tag === undefined || evidence === undefined) { throw new Error('The simulator has no tag ready to confirm'); }
  const review = await post('context/review', { resource: 'mapping', candidate: { id: 'mapping', digest: unsure.view }, edit: { edit: 'confirm', tag, evidence } });
  if (review.state !== 'ready') { throw new Error('The simulated machine could not be reviewed'); }
  await post('context/apply', { digest: review.value.digest, approvals: [] });
  if ((await machines()).total === 0) { throw new Error('The confirmed tag did not appear in the machine list'); }
}

async function sourceConnectAt(page) {
  await setupAt(page, 'Sources');
  await page.locator('.adapter-grid .pkg-act button').first().click();
  const form = page.getByRole('group', { name: 'New source' });
  await form.waitFor();
  return form;
}

async function openNotifications(page) {
  await page.getByRole('button', { name: 'Notifications' }).click();
  const panel = page.getByRole('complementary', { name: 'Notifications' });
  await panel.waitFor();
  await panel.evaluate(async (element) => {
    const shell = element.parentElement;
    await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
    await Promise.all([...(shell?.getAnimations() ?? []), ...element.getAnimations()].map((animation) => animation.finished.catch(() => undefined)));
    const frame = element.getBoundingClientRect();
    const close = element.querySelector('.ask-header button')?.getBoundingClientRect();
    const styles = getComputedStyle(element);
    if (close === undefined || close.right > frame.right || frame.right > document.documentElement.clientWidth + 1
        || styles.opacity !== '1' || frame.width < parseFloat(styles.getPropertyValue('--panel-min'))) {
      throw new Error('Notifications and its close button must fit at the shared panel width');
    }
  });
}

async function checkSourceDates(page) {
  for (const label of ['Last reading', 'Connected since']) {
    const fact = page.locator('.fact-pair').filter({ has: page.getByText(label, { exact: true }) });
    const date = fact.locator('time');
    await date.waitFor();
    const fits = await date.evaluate((element) => {
      const range = document.createRange();
      range.selectNodeContents(element);
      const value = element.closest('dd');
      return range.getClientRects().length === 1 && element.scrollWidth <= element.clientWidth + 1
        && value !== null && element.getBoundingClientRect().width <= value.clientWidth;
    });
    if (!fits) { throw new Error(`${label} must show its full date on one line`); }
  }
}

async function checkEquipmentCodes(page) {
  const codes = page.locator('.position-card:has(option[value="equipment"]:checked) .position-value > .mono');
  await codes.first().waitFor();
  const visible = await codes.evaluateAll((elements) => ['P', 'M'].every((code) => elements.some((element) =>
    element.textContent === code && element.scrollWidth <= element.clientWidth + 1)));
  if (!visible) { throw new Error('Equipment must display its one-letter codes in full'); }
}
/** name → how to reach it (signed in, theme set). */
const shots = {
  'source-connect.built-empty': async (p) => { await sourceConnectAt(p); },
  'source-connect.built-found': async (p) => {
    const form = await sourceConnectAt(p);
    await form.getByRole('button', { name: 'Connect', exact: true }).click();
    const point = p.locator('.points tbody input[type="checkbox"]').first();
    await point.check();
    await p.getByText('1 point from 1 group').scrollIntoViewIfNeeded();
  },
  'source-connect.built-refused': async (p) => {
    const form = await sourceConnectAt(p);
    const address = form.getByLabel(/^Address/u);
    if (!(await address.isVisible())) { await form.locator('details > summary').click(); }
    await address.fill('192.0.2.1');
    await form.getByRole('button', { name: 'Connect', exact: true }).click();
    await p.getByText('Nothing was changed on the live site.', { exact: false }).scrollIntoViewIfNeeded();
  },
  'sources-no-discovery.built': async (p) => {
    await setupAt(p, 'Sources');
    await p.locator('.adapter-grid').waitFor();
    if (await p.getByText('Nothing found on the network yet.').count() > 0) {
      throw new Error('An unscanned network must not claim an empty result');
    }
  },
  'sign-review.built': async (p) => {
    await p.route('**/v1/look', async (route) => {
      if (route.request().postDataJSON()?.operation !== 'setup_draft') { return route.fallback(); }
      const response = await route.fetch();
      if (!response.ok()) { return route.fulfill({ response }); }
      const view = await response.json();
      const connection = (id, adapter, address, points) => ({
        id, adapter, version: '1.0.0', values: { address }, points, secrets: {}, found: [],
        test: { at_ms: Date.now(), ok: true, cause: null }, replaces: false, certificates: {},
      });
      const draft = { ...view.draft, site_name: 'Packaging hall', schema: 'isa95', signed: null,
        sources: [connection('press', 'simulated-reader', 'press.local', ['D:100'])],
        outputs: [connection('broker', 'simulated-sender', 'broker.local', [])],
      };
      const shown = { ...view, draft };
      return route.fulfill({ json: longText ? lengthened(shown) : shown });
    });
    await open(p, '#/setup?step=sign');
    const details = p.locator('.rv-group details').first();
    await details.locator('summary').click();
    await details.scrollIntoViewIfNeeded();
    await p.getByText('I reviewed this draft revision.', { exact: true }).waitFor();
  },
  'sign-review-unavailable.built': async (p) => {
    await p.route('**/v1/look', async (route) => {
      if (route.request().postDataJSON()?.operation !== 'setup_draft') { return route.fallback(); }
      const response = await route.fetch();
      if (!response.ok()) { return route.fulfill({ response }); }
      const view = await response.json();
      const connection = (id, adapter, address, points) => ({
        id, adapter, version: '1.0.0', values: { address }, points, secrets: {}, found: [],
        test: { at_ms: Date.now(), ok: true, cause: null }, replaces: false, certificates: {},
      });
      const draft = { ...view.draft, site_name: 'Packaging hall', schema: 'isa95', signed: null,
        sources: [{ ...connection('press', 'simulated-reader', 'press.local', ['D:100']), replaces: true }],
        outputs: [connection('broker', 'simulated-sender', 'broker.local', [])],
      };
      const shown = { ...view, draft, active: null };
      return route.fulfill({ json: longText ? lengthened(shown) : shown });
    });
    await open(p, '#/setup?step=sign');
    await p.getByText('Signing still applies the new settings.', { exact: false }).scrollIntoViewIfNeeded();
  },
  'duration-editor.built': async (p) => {
    await p.route('**/v1/look', async (route) => {
      if (route.request().postDataJSON()?.operation !== 'setup_choices') { return route.fallback(); }
      const response = await route.fetch();
      if (!response.ok()) { return route.fulfill({ response }); }
      const choices = await response.json();
      const delay = { id: 'poll-delay', label: 'Poll delay', help: '', required: true, max_bytes: 64,
        default: '1000', draft: null, kind: { type: 'unsigned', unit: 'ms', min: 1, max: 5000 } };
      const adapters = choices.adapters.map((item) => item.direction === 'in'
        ? { ...item, setup: { ...item.setup, fields: [delay, ...item.setup.fields] } } : item);
      return route.fulfill({ json: { ...choices, adapters } });
    });
    await setupAt(p, 'Sources');
    await p.locator('.adapter-grid .pkg-act button').first().click();
    const editor = p.locator('.pkg-open .duration').first();
    await editor.locator('select').selectOption('s');
    await editor.locator('input').fill('1.5');
    await editor.scrollIntoViewIfNeeded();
    await p.getByText(/Effective duration:/u).waitFor();
  },
  'setup-unsaved.built': async (p) => {
    await open(p, '#/setup?step=name');
    await p.getByLabel('Site name').fill('Temporary workshop');
    await p.getByText('Unsaved changes', { exact: true }).waitFor();
  },
  'setup-edit-recovery.built': async (p) => {
    await setupAt(p, 'Sources');
    await p.locator('.adapter-grid .pkg-act button').first().click();
    let reviewed = false;
    await p.route('**/v1/set-up/review', (route) => {
      if (reviewed) { return route.fulfill({ status: 409, json: { error: 'conflict' } }); }
      reviewed = true;
      return route.fallback();
    });
    await p.getByRole('button', { name: 'Add to site', exact: true }).click();
    const partial = p.getByRole('alert').filter({ hasText: /changes were saved/u });
    await partial.waitFor();
    await partial.scrollIntoViewIfNeeded();
  },
  'sign-in.built-retry': async (p) => {
    await p.route('**/v1/look', async (route) => {
      if (route.request().postDataJSON()?.operation !== 'screens') { return route.fallback(); }
      return route.fulfill({ status: 503, json: { error: 'unavailable' } });
    });
    await p.reload();
    await p.getByRole('button', { name: 'Retry opening Kyubi' }).waitFor();
  },
  'sign-in.built-starting': async (p) => {
    await p.route('**/v1/first-run', (route) => route.fulfill({ status: 503 }));
    await p.evaluate(() => sessionStorage.removeItem('kyubi.front-door'));
    await p.reload();
    await p.locator('#starting-title').waitFor();
  },
  'home.built': (p) => open(p, '#/'),
  'site.built': (p) => open(p, '#/site'),
  'ask-transport-error.built': async (p) => {
    await p.route('**/v1/data/ask/draft', (route) => route.fulfill({ status: 503, json: { error: 'unavailable' } }));
    await open(p, '#/site?data-ask=sample-draft', true);
    await p.getByText('The draft stopped updating.', { exact: true }).waitFor();
  },
  'site-shared-panel.built-ask': async (p) => {
    await open(p, '#/site', true);
    await p.getByRole('complementary', { name: 'Ask' }).waitFor();
  },
  'site-shared-panel.built-notifications': async (p) => {
    await open(p, '#/site');
    await openNotifications(p);
  },
  'site-overview-ask.built': async (p) => {
    await open(p, '#/site', true);
    await p.locator('.ask-panel').waitFor();
    await p.locator('.site-flow').waitFor();
    const fits = await p.locator('.site-flow').evaluate((diagram) => {
      const frame = diagram.getBoundingClientRect();
      return [...diagram.querySelectorAll('.flow-end')].every((card) => {
        const box = card.getBoundingClientRect();
        const name = card.querySelector('.flow-end-name > .truncate');
        return name !== null && getComputedStyle(name).whiteSpace === 'nowrap'
          && box.right <= frame.right && box.left >= frame.left;
      });
    });
    if (!fits) { throw new Error('Overview nodes must retain one-line names and stay within the diagram'); }
  },
  'site-overview-notifications.built': async (p) => {
    await open(p, '#/site');
    await openNotifications(p);
  },
  'site-fault-toast.built': async (p) => {
    let failed = false;
    await p.route('**/v1/look', async (route) => {
      const body = route.request().postDataJSON();
      if (body?.operation !== 'sources') { return route.fallback(); }
      const response = await route.fetch();
      if (!response.ok()) { return route.fulfill({ response }); }
      const site = await response.json();
      const sources = failed ? site.sources : site.sources.filter((source) => source.state !== 'stopped' && source.state !== 'retrying');
      const sample = { ...site, sources };
      return route.fulfill({ json: longText ? lengthened(sample) : sample });
    });
    await open(p, '#/site');
    await p.locator('.site-flow').waitFor();
    failed = true;
    await p.locator('.notification-toast').waitFor();
  },
  'site-in.built': async (p) => { await open(p, '#/site?tab=in'); await checkSourceDates(p); },
  'site-readings.built': async (p) => { await readingsAt(p); await p.locator('.readings').scrollIntoViewIfNeeded(); await p.waitForTimeout(800); },
  'site-out.built': (p) => open(p, '#/site?tab=out'),
  // What goes where for the picked output: the two-column map, its fit and its lines.
  'site-out-contract.built': async (p) => {
    await open(p, '#/site?tab=out');
    await p.locator('.contract-map').scrollIntoViewIfNeeded();
    await p.waitForTimeout(400);
  },
  'write-receipt.built': async (p) => {
    await p.route('**/v1/look', async (route) => {
      if (route.request().postDataJSON()?.operation !== 'writes') { return route.fallback(); }
      const response = await route.fetch();
      if (!response.ok()) { return route.fulfill({ response }); }
      const view = await response.json();
      const last = view.last.map((item) => {
        if (item.id !== 'w-2') { return item; }
        const step = (actor, value, evidence) => ({ at_ms: item.at_ms, actor, value, evidence });
        return { ...item, receipt: {
          requested: step('Requester', item.value, 'write #24'), expires_ms: null,
          approved: step('Approver', null, 'write #25'), attempted: step(null, item.value, 'write #26'),
          before: step(null, 35, 'write #27'), readback: step(null, item.value, 'write #28'), evidence: 'write #29',
        } };
      });
      const shown = { ...view, last };
      return route.fulfill({ json: longText ? lengthened(shown) : shown });
    });
    await open(p, '#/site?tab=writes&write=w-2');
    await p.locator('#write-receipt-title').waitFor();
  },
  'site-writes.built': (p) => open(p, '#/site?tab=writes'),
  'kept-visualisers.built-empty': async (p) => {
    await open(p, '#/site?tab=kept');
    await p.getByRole('combobox', { name: 'Add a signal' }).waitFor();
    if (await p.locator('.trend-slots iframe').count() !== 0) { throw new Error('An empty trend has no visualiser frames'); }
  },
  'kept-visualisers.built-one': async (p) => {
    await open(p, '#/site?tab=kept');
    const picker = p.getByRole('combobox', { name: 'Add a signal' });
    await picker.selectOption({ index: 1 });
    await p.locator('.trend-slots iframe').first().waitFor();
  },
  'site-kept.built': async (p) => { await open(p, '#/site?tab=kept'); await p.waitForTimeout(1500); },
  'site-kept-log.built': async (p) => { await open(p, '#/site?tab=kept'); await p.locator('#kept-chain').scrollIntoViewIfNeeded(); await p.waitForTimeout(500); },
  'drawings.built': (p) => open(p, '#/model?tab=drawings'),
  'tag-selection.built': async (p) => {
    await open(p, '#/site?tab=tags');
    await p.locator('tbody input[type="checkbox"]:enabled').first().check();
    await p.locator('#tags-search').fill('unmatched tag name');
    const selection = p.getByText(/0 selected on this page/u);
    await selection.waitFor();
    await selection.scrollIntoViewIfNeeded();
  },
  'catalogue-reach.built': async (p) => {
    await p.route('**/v1/look', (route) => {
      if (route.request().postDataJSON()?.operation !== 'machines') { return route.fallback(); }
      return route.fulfill({ json: longText ? lengthened(contract.machines) : contract.machines });
    });
    await open(p, '#/model?tab=plant');
    await p.getByRole('searchbox', { name: 'Search machines' }).fill('press');
    await p.getByRole('button', { name: /^Select Press/u }).waitFor();
  },
  'machine.built-now': async (p) => {
    await oneMachine(p);
    await open(p, '#/model?tab=plant&node=machine');
    const name = await p.locator('.machine-select[aria-current="true"] .truncate').textContent();
    if (!name) { throw new Error('The selected machine is missing from the list'); }
    await p.getByRole('heading', { name, exact: true }).waitFor();
    const padded = await p.locator('.machine-select[aria-current="true"]').evaluate((row) => {
      const bounds = row.getBoundingClientRect();
      const label = row.querySelector('.truncate')?.getBoundingClientRect();
      const count = row.querySelector('small')?.getBoundingClientRect();
      const padding = parseFloat(getComputedStyle(row).getPropertyValue('--space-3'));
      return label !== undefined && count !== undefined
        && label.left - bounds.left >= padding && bounds.right - count.right >= padding;
    });
    if (!padded) { throw new Error('The highlighted machine row must pad both sides'); }
  },
  'machine.built-documents': async (p) => { await oneMachine(p); await open(p, '#/model?tab=plant&node=machine&machine=documents'); },
  'machine.built-history': async (p) => { await oneMachine(p); await open(p, '#/model?tab=plant&node=machine&machine=history'); },
  'relationship-remove.built': async (p) => {
    await p.route('**/v1/look', (route) => {
      const operation = route.request().postDataJSON()?.operation;
      if (operation !== 'relationships' && operation !== 'measures') { return route.fallback(); }
      const view = operation === 'relationships' ? contract.relationships
        : { ...contract.measures, machine: contract.machines.page.items[0] };
      return route.fulfill({ json: longText ? lengthened(view) : view });
    });
    await open(p, '#/model?tab=plant&node=machine&machine=relationships');
    const remove = p.getByRole('button', { name: /^Remove /u }).first();
    if (longText) { await remove.press('Enter'); } else { await remove.click(); }
    await p.getByLabel('Why remove this relationship?').scrollIntoViewIfNeeded();
  },
  'relationships.built': async (p) => { await oneMachine(p); await open(p, '#/model?tab=plant&node=machine&machine=relationships'); },
  // The operator journey of a relationship: said on the machine, waiting on Decisions, approved
  // there, then drawn on the machine (the fake engine keeps what it was told).
  // Each size and theme runs the journey again on the same engine: a relation not yet said is
  // chosen each time (the four that name press-1).
  'relationships-proposed.built': async (p) => {
    await oneMachine(p);
    await open(p, '#/model?tab=plant&node=machine&machine=relationships');
    const say = p.getByLabel('Say a relationship');
    await say.waitFor();
    if (await p.getByText('waits on Decisions', { exact: false }).count() > 0) { return; }
    for (const sentence of ['feed-pump feeds press-1', 'press-1 feeds oil-tank', 'press-1 feeds feed-pump', 'oil-tank feeds press-1']) {
      await say.fill(sentence);
      await p.getByRole('button', { name: 'Propose' }).click();
      const said = p.locator('[role="status"], [role="alert"]').filter({ hasText: /waits on Decisions|Kyubi|machine|already/u });
      await said.first().waitFor();
      if (await p.getByText('It waits on Decisions', { exact: false }).count() > 0) { return; }
    }
  },
  'decisions-relationships.built': (p) => open(p, '#/decisions?filter=relationships'),
  'relationships-confirmed.built': async (p) => {
    await open(p, '#/decisions?filter=relationships');
    const approve = p.getByRole('button', { name: /^Approve .* feeds /u });
    if (await approve.count() > 0) {
      await approve.first().click();
      await p.getByText('Approved relationships are in the model', { exact: false }).waitFor();
    }
    await open(p, '#/model?tab=plant&node=machine&machine=relationships');
    await p.getByRole('button', { name: /^(feeds|fed by): /u }).first().waitFor();
  },
  'write-inbox.built': async (p) => {
    await p.route('**/v1/look', async (route) => {
      if (route.request().postDataJSON()?.operation !== 'writes') { return route.fallback(); }
      const response = await route.fetch();
      if (!response.ok()) { return route.fulfill({ response }); }
      return route.fulfill({ json: { ...await response.json(), you_approve: true } });
    });
    await open(p, '#/decisions?filter=writes');
    await p.getByRole('table', { name: 'Writes waiting for approval' }).waitFor();
  },
  'decisions.built': (p) => open(p, '#/decisions'),
  'decisions-names.built': (p) => open(p, '#/decisions?filter=names'),
  'decisions-learning.built': (p) => open(p, '#/decisions?filter=learning'),
  'learning.built': (p) => open(p, '#/learning'),
  'learning-curve.built': (p) => open(p, '#/learning?pack=pump-curve'),
  'learning-model.built': (p) => open(p, '#/learning?pack=energy-per-machine'),
  'teach.built': (p) => open(p, '#/learning/teach'),
  'rules.built': (p) => open(p, '#/rules'),
  'rules-new.built': async (p) => { await open(p, '#/rules'); await clickFirst(p, /^New rule$/u); },
  'site-tags.built': async (p) => { await open(p, '#/site?tab=tags'); await checkEquipmentCodes(p); },
  'rule-edit.built': (p) => open(p, '#/rules?rule=hot-tank&tab=change'),
  'rule-history.built': (p) => open(p, '#/rules?rule=hot-tank&tab=history'),
  'rule-promote.built': (p) => open(p, '#/rules?rule=hot-tank&tab=sites'),
  'ask-rules.built': (p) => open(p, '#/rules', true),
  'ask-rules-live.built-drafting': (p) => askRules(p, 0),
  'ask-rules-live.built-ready': (p) => askRules(p, 1),
  'setup-33.built': async (p) => { await setupAt(p, 'Sources'); await clickFirst(p, /^Edit$/u); },
  'setup-second-reader.built': async (p) => {
    await setupAt(p, 'Sources');
    await p.locator('#site-in').waitFor();
    const rows = p.locator('.added-list > li');
    for (const name of ['review-reader-1', 'review-reader-2'].slice(await rows.count())) {
      await p.getByRole('button', { name: /^Add Simulated reader/u }).click();
      const form = p.getByRole('group', { name: 'New source' });
      await form.locator('#new-in').fill(name);
      await form.getByRole('button', { name: 'Add to site' }).click();
      await p.getByRole('button', { name: `Edit ${name}`, exact: true }).waitFor();
    }
    const row = rows.nth(1);
    await row.getByRole('button', { name: /^Edit/u }).click();
    await row.locator('.cfgbox').waitFor();
    await row.locator('.added-row').scrollIntoViewIfNeeded();
  },
  'setup-2-edit.built': async (p) => { await setupAt(p, 'Schema'); await p.locator('main summary').first().click().catch(() => {}); await clickFirst(p, /Rename/u); },
  'setup-1.built': (p) => setupAt(p, 'Name'),
  'setup-1-templates.built': (p) => open(p, '#/setup?step=name'),
  'setup-2.built': (p) => setupAt(p, 'Schema'),
  'setup-2-preview.built': async (p) => { await setupAt(p, 'Schema'); await clickFirst(p, /^Preview$/u); await p.waitForTimeout(800); },
  'setup-3.built': async (p) => { await setupAt(p, 'Sources'); await realCards(p); },
  'setup-4.built': async (p) => { await setupAt(p, 'Tag names'); await checkEquipmentCodes(p); },
  'setup-5.built': async (p) => { await setupAt(p, 'Outputs'); await realCards(p); },
  'setup-6.built': (p) => setupAt(p, 'Check and sign'),
};
async function wizard(page, theme, w, h, only) {
  await page.route('**/v1/first-run', (r) => r.fulfill({ json: { step: 'admin', code_required: true } }));
  await page.route('**/v1/first-run/admin', (r) => r.fulfill({ json: { token: 'disposable-session', name: 'Anna' } }));
  await page.route('**/v1/first-run/recovery', (r) => r.fulfill({ json: { key: 'K7QF-2M9X-VR4D-8HTL-PW3C' } }));
  await page.route('**/v1/first-run/finish', (r) => r.fulfill({ json: { step: 'done' } }));
  await page.goto(`${BASE}/#/`);
  await page.evaluate((t) => { localStorage.clear(); sessionStorage.clear(); localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme: t, askOpen: false, dismissedFault: null })); }, theme);
  await page.reload();
  await page.waitForSelector('#first-run-code');
  const shot = async (name) => { if (name.includes(only)) { await page.screenshot({ path: join(V27, `${name}.png`) }); await checked(page, name); made += 1; } };
  if (w === 1280) { await shot(`install-wizard.built-step1-why-${w}x${h}-${theme}`); }
  await page.fill('#first-run-code', '4821-7736');
  await page.fill('#first-run-name', 'Anna');
  await page.fill('#first-run-password', 'correct horse battery');
  await page.locator('#first-run-password').blur();
  await page.waitForTimeout(400);
  await shot(`install-wizard.built-step1-${w}x${h}-${theme}`);
  await page.click('button[type=submit]');
  await page.waitForSelector('#recovery-key-label');
  await page.locator('main button.btn-2').first().click();
  await page.waitForSelector('.recovery-key');
  if (w === 1280) { await shot(`install-wizard.built-step2-why-${w}x${h}-${theme}`); }
  await page.check('.stored-check input');
  await page.waitForTimeout(400);
  await shot(`install-wizard.built-step2-${w}x${h}-${theme}`);
  await page.click('button[type=submit]');
  await page.waitForTimeout(1200);
  await shot(`install-wizard.built-step3-${w}x${h}-${theme}`);
  await page.unrouteAll({ behavior: 'ignoreErrors' });
}

/** Owner-facing "after" pictures of the UX polish, beside their "before" (kept as history). */
const polish = { home: '#/', site: '#/site', model: '#/model', rules: '#/rules', decisions: '#/decisions' };

const only = process.argv[2] ?? '';
const browser = await chromium.launch();
let made = 0;
/** Every screen shot passes the layout check (tools/screens/layout.mjs); a failure fails the run. */
const failures = [];
async function checked(page, shot) {
  for (const problem of await layoutProblems(page)) { failures.push(`${shot}: ${problem}`); }
}
for (const theme of THEMES) {
  for (const [w, h] of SIZES) {
    const context = await browser.newContext({ viewport: { width: w, height: h } });
    const page = await context.newPage();
    await stub(page, { ask: true });
    await signIn(page, theme);
    for (const [name, reach] of Object.entries(shots)) {
      if (!name.includes(only)) { continue; }
      try { await reach(page); } catch (error) {
        failures.push(`${name}-${w}x${h}-${theme}: could not be reached: ${String(error).split('\n')[0]}`);
        if (process.env.KYUBI_SHOTS_FAILED !== undefined) { await page.screenshot({ path: join(process.env.KYUBI_SHOTS_FAILED, `${name}-${w}x${h}-${theme}.png`) }); }
        continue;
      }
      const design = name.slice(0, name.indexOf('.built'));
      const beside = existsSync(join(ROOT, 'docs/designs', `${design}.html`)) ? join(ROOT, 'docs/designs') : V27;
      await page.screenshot({ path: join(beside, `${name}-${w}x${h}-${theme}.png`) });
      await checked(page, `${name}-${w}x${h}-${theme}`);
      await page.unrouteAll({ behavior: 'wait' });
      await stub(page, { ask: true });
      made += 1;
    }
    if ('install-wizard'.includes(only) || only.startsWith('install-wizard')) {
      const fresh = await browser.newContext({ viewport: { width: w, height: h } });
      await wizard(await fresh.newPage(), theme, w, h, only);
      await fresh.close();
    }
    for (const [name, route] of Object.entries(polish)) {
      if (!`polish-${name}`.includes(only)) { continue; }
      await open(page, route);
      await page.screenshot({ path: join(V27, 'ux-polish', `${name}.after-${w}x${h}-${theme}.png`) });
      await checked(page, `polish-${name}-${w}x${h}-${theme}`);
      made += 1;
    }
    await page.unrouteAll({ behavior: 'wait' });
    await context.close();
  }
}
if ('ask-setup'.includes(only) || only.startsWith('ask-setup')) {
  const LANE = join(ROOT, 'tasks/lanes/ask-setup');
  for (const theme of THEMES) {
    const context = await browser.newContext({ viewport: { width: 1366, height: 768 }, deviceScaleFactor: 2 });
    const page = await context.newPage();
    await stub(page, { ask: false });
    await signIn(page, theme);
    await open(page, '#/settings?section=ask');
    await page.screenshot({ path: join(LANE, `settings-ask-${theme}.png`), fullPage: true });
    await page.getByRole('radio', { name: /Claude/u }).first().check().catch(() => {});
    await page.waitForTimeout(300);
    await page.screenshot({ path: join(LANE, `settings-ask-claude-${theme}.png`), fullPage: true });
    await open(page, theme === 'dark' ? '#/rules' : '#/settings', true);
    await page.screenshot({ path: join(LANE, theme === 'dark' ? 'ask-off-dark.png' : 'settings-ask-off-light.png') });
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    await stub(page, { ask: true });
    await page.route('**/v1/uploads', (r) => r.fulfill({ json: contract.upload }));
    await open(page, '#/rules', true);
    await page.locator('aside input[type=file]').first().setInputFiles({ name: 'pumps.txt', mimeType: 'text/plain', buffer: Buffer.from('P-101 seal temperature\n') }).catch(() => {});
    await page.waitForTimeout(800);
    await page.screenshot({ path: join(LANE, `ask-attach-${theme}.png`) });
    made += 5;
    await page.unrouteAll({ behavior: 'wait' });
    await context.close();
  }
}
// The long-text pass (owner 2026-11-23): every screen again with 500-character values, at the
// smallest size: nothing wraps mid-word, overflows its box or widens the page.
// A ratchet (review 2026-11-23): each screen's count of long-text findings may only go down from
// tools/screens/long-text-baseline.json; a screen not in it must have none. KYUBI_SHOTS_LONG=0 skips.
const baseline = JSON.parse(readFileSync(join(import.meta.dirname, 'long-text-baseline.json'), 'utf8'));
if (process.env.KYUBI_SHOTS_LONG !== '0') {
  longText = true;
  const context = await browser.newContext({ viewport: { width: 1280, height: 720 } });
  const page = await context.newPage();
  await stub(page, { ask: true });
  await signIn(page, 'light');
  for (const [name, reach] of [...Object.entries(shots).filter(([n]) => (!n.startsWith('setup') || n === 'setup-edit-recovery.built' || n === 'setup-unsaved.built')), ...Object.entries(polish).map(([n, route]) => [`polish-${n}`, (p) => open(p, route)])]) {
    if (!name.includes(only)) { continue; }
    try { await reach(page); } catch (error) { failures.push(`${name} long text: could not be reached: ${String(error).split('\n')[0]}`); continue; }
    const found = await longTextProblems(page);
    const allowed = baseline[name] ?? 0;
    if (found.length > allowed) {
      failures.push(`${name} long text: ${String(found.length)} findings, the baseline allows ${String(allowed)}:`);
      for (const problem of found) { failures.push(`  ${name} long text: ${problem}`); }
    } else if (found.length < allowed) {
      console.log(`${name}: long-text findings down to ${String(found.length)} from ${String(allowed)}; lower its baseline`);
    }
  }
  await context.close();
  longText = false;
}
await browser.close();
console.log(`made ${made} screenshots`);
if (failures.length > 0) {
  console.error(`layout check failed on ${failures.length} point(s):`);
  for (const failure of failures) { console.error(`  ${failure}`); }
  process.exitCode = 1;
}
