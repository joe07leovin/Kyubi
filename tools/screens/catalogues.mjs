// Every catalogue (schemas, the first run's connectors, set-up › Sources, Settings › Packages) at 10
// and at 500 items, light theme, each beside its v27 mockup, against the simulated front door; the
// item lists are generated EXAMPLE data fed through the engine's own answer shapes.
// node tools/screens/catalogues.mjs [filter]
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const { chromium } = createRequire(import.meta.url)('playwright');
const ROOT = join(import.meta.dirname, '..', '..');
const V27 = join(ROOT, 'docs/designs/v27');
const OUT = join(V27, 'ux-review-2');
const BASE = process.env.KYUBI_SHOTS_BASE ?? 'http://127.0.0.1:9471';
const TOKEN = process.env.KYUBI_FRONT_DOOR_TOKEN ?? 'try-it-token-1234567890';
const contract = JSON.parse(readFileSync(join(ROOT, 'web/src/api/contract.json'), 'utf8'));
const only = process.argv[2] ?? '';
const [W, H] = [1280, 720];
const KINDS = [['Standards', 'Plant'], ['Company', 'Business'], ['Partners', 'Output']];
const ICON = ['M3 3.5h10v9H3z'];

const schemas = (n, base) => Array.from({ length: n }, (_, at) => ({
  ...base, id: `pack-${at}`, title: `Pack ${at} · EXAMPLE`, line: `Plant hierarchy variant ${at}`,
  category: KINDS[at % 3][0], recommended: at % 7 === 0, in_use: false,
}));
const plugins = (n) => Array.from({ length: n }, (_, at) => ({
  id: `native-example-${at}`, version: '1.0.0', group: ['plant', 'business', 'out'][at % 3], description: `Reads or sends EXAMPLE system ${at}.`,
  icon: ICON, tags: [KINDS[at % 3][1], 'EXAMPLE'], ticked: at % 9 === 0, suggested: at % 9 === 0, installed: false,
}));

async function signIn(page) {
  await page.goto(`${BASE}/#/`);
  await page.fill('input', TOKEN);
  await page.click('button[type=submit]');
  await page.waitForSelector('nav[aria-label="Main"]');
  await page.evaluate(() => localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme: 'light', askOpen: false, dismissedFault: null })));
}

/** The engine's answers for one look operation replaced by `body`. */
async function answer(page, operation, body) {
  await page.route('**/v1/look', async (route) => {
    const asked = route.request().postDataJSON() ?? {};
    if (asked.operation === operation) { return route.fulfill({ json: body(await (await route.fetch()).json()) }); }
    return route.fallback();
  });
}

/** The set-up wizard walked as a person does until `target` is its current step. */
async function walkTo(page, target) {
  await page.goto(`${BASE}/#/setup?step=name`);
  await page.waitForTimeout(1200);
  const name = page.getByLabel('Site name');
  if (await name.count() > 0 && (await name.inputValue()) === '') { await name.fill('Site A'); }
  for (let tries = 0; tries < 6; tries += 1) {
    const at = ((await page.locator('[aria-current="step"]').first().textContent()) ?? '').replace(/^\d+/u, '').trim();
    if (at === target) { return; }
    const next = page.locator('main').getByRole('button', { name: /^Next/u }).last();
    if (await next.count() === 0 || await next.isDisabled()) { return; }
    await next.click();
    await page.waitForTimeout(1500);
  }
}

const catalogues = {
  schemas: ['setup.html?step=2', async (page, n) => {
    await answer(page, 'setup_choices', (real) => ({ ...real, schemas: schemas(n, real.schemas.find((c) => c.recommended) ?? contract.setup_choices.schemas[0]) }));
    // A generated pack previews as the shipped ISA-95 does: the real encoder's answer for it.
    await page.route('**/v1/look', async (route) => {
      const asked = route.request().postDataJSON() ?? {};
      if (asked.operation !== 'schema_preview') { return route.fallback(); }
      const real = await route.fetch({ postData: JSON.stringify({ ...asked, pack: 'isa95', levels: null }) });
      return route.fulfill({ json: { ...(await real.json()), pack: asked.pack } });
    });
    await walkTo(page, 'Schema');
  }],
  sources: ['setup.html?step=3', async (page, n) => {
    await answer(page, 'setup_choices', (real) => {
      const reader = real.adapters.find((a) => a.direction === 'in');
      return { ...real, adapters: [...real.adapters.filter((a) => a.direction !== 'in'), ...Array.from({ length: n }, (_, at) => ({
        ...reader, id: `example-reader-${at}`, setup: { ...reader.setup, label: `Reader ${at} · EXAMPLE`, description: `Reads EXAMPLE system ${at}.` },
        presentation: { icon: ICON, tags: [KINDS[at % 3][1], 'Poll'] },
      }))] };
    });
    await walkTo(page, 'Sources');
  }],
  packages: ['settings.html', async (page, n) => {
    await answer(page, 'packages', (real) => ({ ...real, bundled: plugins(n), last: [] }));
    await page.goto(`${BASE}/#/settings`);
    await page.locator('#settings-packages-search').scrollIntoViewIfNeeded().catch(() => {});
  }],
  'first-run': ['install-wizard.html', async (page, n) => {
    await page.route('**/v1/first-run', (r) => r.fulfill({ json: { step: 'admin', code_required: true } }));
    await page.route('**/v1/first-run/admin', (r) => r.fulfill({ json: { token: 'disposable-session', name: 'Anna' } }));
    await page.route('**/v1/first-run/recovery', (r) => r.fulfill({ json: { key: 'K7QF-2M9X-VR4D-8HTL-PW3C' } }));
    await page.route('**/v1/first-run/plugins', (r) => r.fulfill({ json: { plugins: plugins(n) } }));
    await page.goto(`${BASE}/#/`);
    await page.evaluate(() => { localStorage.clear(); sessionStorage.clear(); localStorage.setItem('kyubi.viewer.preferences.v1', JSON.stringify({ theme: 'light', askOpen: false, dismissedFault: null })); });
    await page.reload();
    await page.waitForSelector('#first-run-code');
    await page.fill('#first-run-code', '4821-7736');
    await page.fill('#first-run-name', 'Anna');
    await page.fill('#first-run-password', 'correct horse battery');
    await page.click('button[type=submit]');
    await page.waitForSelector('#recovery-key-label');
    await page.locator('main button.btn-2').first().click();
    await page.waitForSelector('.recovery-key');
    await page.check('.stored-check input');
    await page.click('button[type=submit]');
  }],
};

const browser = await chromium.launch();
let made = 0;
for (const [name, [mock, reach]] of Object.entries(catalogues)) {
  if (!name.includes(only)) { continue; }
  for (const n of [10, 500]) {
    const context = await browser.newContext({ viewport: { width: W, height: H } });
    const page = await context.newPage();
    if (name !== 'first-run') { await signIn(page); }
    await reach(page, n);
    await page.waitForTimeout(1800);
    const built = (await page.screenshot()).toString('base64');
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    const [file, query] = mock.split('?');
    await page.goto(`${pathToFileURL(join(V27, file)).href}${query === undefined ? '' : `?${query}`}`);
    await page.waitForTimeout(600);
    const right = (await page.screenshot()).toString('base64');
    await page.setViewportSize({ width: W * 2 + 16, height: H });
    await page.setContent(`<body style="margin:0;display:flex;gap:16px;background:#888"><img src="data:image/png;base64,${built}" width="${W}" height="${H}"><img src="data:image/png;base64,${right}" width="${W}" height="${H}"></body>`);
    await page.screenshot({ path: join(OUT, `catalogue-${name}-${n}-light.png`) });
    made += 1;
    await context.close();
  }
}
await browser.close();
console.log(`made ${made} catalogue pairs`);
