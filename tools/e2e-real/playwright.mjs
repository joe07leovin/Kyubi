// The real-engine walk in Playwright (the same steps as the Cypress specs, web/cypress/real/walk.json):
// for machines without the Cypress binary. Exits non-zero at the first step that fails, with the
// engine's last log lines.
//   KYUBI_E2E_PROGRAM=<program folder> node tools/e2e-real/playwright.mjs
import { createRequire } from 'node:module';
import { execSync } from 'node:child_process';
import { mkdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { start, step, typedAt } from './launch.mjs';

const WALK = JSON.parse(readFileSync(new URL('../../web/cypress/real/walk.json', import.meta.url), 'utf8'));

/** A value from the walk, with $names taken from the world (as web/cypress/real/play.ts). */
function value(v, world) {
  const text = String(v);
  if (!text.startsWith('$')) return text;
  const named = { $code: world.code, $port: String(world.broker.port), $ca: world.ca, $user: world.broker.user, $password: world.broker.password, $webhook: world.webhook.url };
  if (!(text in named)) throw new Error(`the walk names ${text}, which the world does not have`);
  return named[text];
}

function playwright() {
  try {
    return createRequire(import.meta.url)('playwright');
  } catch {
    const root = execSync('npm root -g', { encoding: 'utf8' }).trim();
    return createRequire(join(root, 'noop.js'))('playwright');
  }
}

async function press(page, text) {
  for (const role of ['button', 'link']) {
    const found = page.getByRole(role, { name: text, exact: true });
    if (await found.count() > 0) return found.first().click();
  }
  return page.getByText(text, { exact: true }).first().click();
}

async function act(page, world, [kind, a, b]) {
  switch (kind) {
    case 'visit': return page.goto(world.url + a);
    case 'label': return page.getByLabel(a, { exact: true }).fill(value(b, world));
    case 'fill': return page.locator(a).fill(value(b, world));
    case 'select': return page.locator(a).selectOption({ label: b });
    case 'upload': return page.locator(a).setInputFiles(value(b, world));
    case 'tick': return page.getByLabel(new RegExp(`^${a.replace(/[.*+?^${}()|[\]\\/]/g, '\\$&')}`)).check();
    case 'press': return press(page, a);
    case 'pressAt': return page.locator(a).first().click();
    case 'delivered': {
      const end = Date.now() + (a ?? 60) * 1000;
      while (world.webhook.bodies().length === 0) {
        if (Date.now() > end) throw new Error('the webhook received no record');
        await new Promise((r) => setTimeout(r, 500));
      }
      return undefined;
    }
    case 'typed': {
      const end = Date.now() + (b ?? 60) * 1000;
      for (;;) {
        const missing = typedAt(world.webhook.bodies(), a);
        if (missing === null) return undefined;
        if (Date.now() > end) throw new Error(missing);
        await new Promise((r) => setTimeout(r, 1000));
      }
    }
    case 'gone': return page.locator(a).first().waitFor({ state: 'detached', timeout: 20000 });
    case 'see': return page.getByText(a).first().waitFor({ state: 'visible', timeout: (b ?? 20) * 1000 });
    default: throw new Error(`unknown walk action ${kind}`);
  }
}

const world = await start();
const browser = await playwright().chromium.launch();
const page = await browser.newPage({ viewport: { width: 1366, height: 900 } });
page.setDefaultTimeout(30000);
const began = Date.now();
let failed = null;
// Expected-pending steps that failed: each is said, the walk goes on, and the run still fails.
const pendingFailed = [];
try {
  for (const [i, s] of WALK.entries()) {
    step(`${i + 1}/${WALK.length} ${s.say}${s.pending ? ' (expected-pending)' : ''}`);
    try {
      for (const a of s.act) await act(page, world, a);
      if (s.pending) step(`  passed although expected-pending: drop its pending note`);
    } catch (e) {
      if (!s.pending) throw e;
      // An expected-pending step still fails the run, said as such: never silently skipped.
      const said = `EXPECTED-PENDING ${i + 1}: ${s.pending}. ${e.message.split('\n')[0]}`;
      step(said);
      pendingFailed.push(said);
    }
  }
  step(`walked in ${Math.round((Date.now() - began) / 1000)} s`);
  if (pendingFailed.length > 0) throw new Error(`${pendingFailed.length} expected-pending step(s) failed`);
  if (process.env.KYUBI_E2E_SHOTS) {
    mkdirSync(process.env.KYUBI_E2E_SHOTS, { recursive: true });
    await page.screenshot({ path: join(process.env.KYUBI_E2E_SHOTS, 'end.png'), fullPage: true });
  }
} catch (e) {
  failed = e;
  const shots = process.env.KYUBI_E2E_SHOTS ?? join(world.dir, 'shots');
  mkdirSync(shots, { recursive: true });
  await page.screenshot({ path: join(shots, 'failed.png') }).catch(() => undefined);
  step(`FAILED: ${e.message.split('\n')[0]} (screenshot ${join(shots, 'failed.png')})`);
  step(`engine log, last lines:\n${world.log().split('\n').slice(-15).join('\n')}`);
} finally {
  await browser.close();
  world.stop();
}
process.exit(failed ? 1 : 0);
