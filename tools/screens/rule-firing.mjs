// Capture the live Rules detail for a firing already identified in the synthetic
// destination. Pass the rule id, version and event time from that firing's evidence.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';

const [site, rule, versionText, timeText, output] = process.argv.slice(2);
if (!site || !rule || !/^\d+$/.test(versionText) || !/^\d+$/.test(timeText) || !output) {
  throw new Error('Usage: node rule-firing.mjs SITE RULE VERSION EVENT_TIME_MS SCREENSHOT');
}
const { chromium } = createRequire(import.meta.url)('playwright');
const url = new URL(site);
url.hash = '/rules?' + new URLSearchParams({ rule });
const token = process.env.KYUBI_PROOF_RULE_TOKEN;
if (!token) throw new Error('Set KYUBI_PROOF_RULE_TOKEN to the synthetic site viewer token');
const browser = await chromium.launch();
try {
  const context = await browser.newContext();
  await context.addInitScript(({ origin, token }) => {
    if (window.location.origin === origin) sessionStorage.setItem('kyubi.front-door', token);
  }, { origin: url.origin, token });
  const page = await context.newPage();
  const viewPromise = page.waitForResponse(async (response) => {
    if (new URL(response.url()).origin !== url.origin ||
        new URL(response.url()).pathname !== '/v1/look' ||
        response.request().method() !== 'POST' || !response.ok()) return false;
    const query = response.request().postDataJSON();
    if (query?.operation !== 'rule' || query.id !== rule) return false;
    const view = await response.json();
    return view.rule?.id === rule && view.rule.state === 'firing' &&
      view.rule.since_ms === Number(timeText) && view.version === Number(versionText);
  });
  const [response] = await Promise.all([viewPromise, page.goto(url.href)]);
  const view = await response.json();
  assert.ok(view.approved_by, 'the firing version must have a reviewer');
  const detail = page.getByRole('region', { name: rule, exact: true });
  await detail.locator('.rule-head .state').filter({ hasText: /\bfiring\b/i }).waitFor();
  await detail.getByText(view.rule.name, { exact: true }).first().waitFor();
  await page.screenshot({ path: output });
  console.log(JSON.stringify({ rule, version: view.version, firing_since_ms: view.rule.since_ms, output }));
} finally {
  await browser.close();
}
