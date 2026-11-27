// Each built screen beside its v27 mockup, light theme, one picture per pair:
// docs/designs/v27/ux-review-2/<name>-light.png. Run after shoot.mjs:
// node tools/screens/pairs.mjs [filter]
import { createRequire } from 'node:module';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const { chromium } = createRequire(import.meta.url)('playwright');
const ROOT = join(import.meta.dirname, '..', '..');
const V27 = join(ROOT, 'docs/designs/v27');
const only = process.argv[2] ?? '';
const [W, H] = [1280, 720];

/** pair name → [built screenshot, v27 mockup page]. */
const pairs = {
  home: ['ux-polish/home.after', 'home.html'],
  'setup-name': ['setup-1.playwright', 'setup.html?step=1'],
  'setup-schema': ['setup-2.playwright', 'setup.html?step=2'],
  'setup-sources': ['setup-3.playwright', 'setup.html?step=3'],
  'setup-tags': ['setup-4.playwright', 'setup.html?step=4'],
  'setup-outputs': ['setup-5.playwright', 'setup.html?step=5'],
  'setup-sign': ['setup-6.playwright', 'setup.html?step=6'],
};

const browser = await chromium.launch();
const page = await (await browser.newContext({ viewport: { width: W, height: H } })).newPage();
let made = 0;
for (const [name, [built, mock]] of Object.entries(pairs)) {
  if (!name.includes(only)) { continue; }
  const [file, query] = mock.split('?');
  await page.goto(`${pathToFileURL(join(V27, file)).href}${query === undefined ? '' : `?${query}`}`);
  await page.waitForTimeout(600);
  const right = (await page.screenshot()).toString('base64');
  const left = readFileSync(join(V27, built.includes('/') ? `${built}-${W}x${H}-light.png` : `${built}-${W}x${H}-light.png`)).toString('base64');
  await page.setViewportSize({ width: W * 2 + 16, height: H });
  await page.setContent(`<body style="margin:0;display:flex;gap:16px;background:#888"><img src="data:image/png;base64,${left}" width="${W}" height="${H}"><img src="data:image/png;base64,${right}" width="${W}" height="${H}"></body>`);
  await page.screenshot({ path: join(V27, 'ux-review-2', `${name}-light.png`) });
  await page.setViewportSize({ width: W, height: H });
  made += 1;
}
await browser.close();
console.log(`made ${made} pairs`);
