// The layout check catches what it says it does, on small pages made for it:
//   node tools/screens/layout.test.mjs
import { createRequire } from 'node:module';
import assert from 'node:assert/strict';
import { layoutProblems, longTextProblems, lengthened } from './layout.mjs';

const { chromium } = createRequire(import.meta.url)('playwright');
const box = 'border:1px solid #888;background:#eee;padding:16px;height:40px';
const pages = {
  clean: `<main style="display:flex;flex-direction:column;gap:8px;padding:16px"><div style="${box}">one</div><div style="${box}">two</div></main>`,
  touching: `<main style="padding:16px"><div style="${box}">one</div><div style="${box}">two</div></main>`,
  cramped: `<main style="padding:16px"><div style="border:1px solid #888;padding:2px;width:300px;height:60px">text at the edge</div></main>`,
  crampedLabel: `<main><section style="border:1px solid #888;padding:16px 0;width:300px"><div><label for="machines"><span>Search machines</span></label></div><input id="machines" type="search"></section></main>`,
  spacedLabel: `<main><section style="border:1px solid #888;padding:16px;width:300px"><div><label for="machines"><span>Search machines</span></label></div><input id="machines" type="search"></section></main>`,
  joinedSetting: `<main><ul><li><div style="${box}">Reader</div><section style="${box};margin-top:1px">Settings</section></li></ul></main>`,
  wide: `<main><div style="width:3000px;height:30px"></div></main>`,
  nested: `<main style="padding:16px"><div style="${box};height:auto"><div style="${box}">only child</div></div></main>`,
  tabs: `<main><div class="tab-panel"><div class="view-tabs" style="height:30px">tabs</div><div class="tab-body" style="padding-top:8px"><p style="margin:0">body</p></div></div></main>`,
  loose: `<main><div class="view-tabs" style="height:30px">tabs</div></main>`,
};
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
const check = async (html) => { await page.setContent(`<body style="margin:0">${html}</body>`); return layoutProblems(page); };
assert.deepEqual(await check(pages.clean), []);
assert.match((await check(pages.touching)).join('\n'), /0px apart/u);
assert.match((await check(pages.cramped)).join('\n'), /from the border/u);
assert.match((await check(pages.crampedLabel)).join('\n'), /Search machines.*from the border/u);
assert.deepEqual(await check(pages.spacedLabel), []);
assert.match((await check(pages.joinedSetting)).join('\n'), /1px apart/u);
assert.match((await check(pages.wide)).join('\n'), /wider than the window/u);
assert.match((await check(pages.nested)).join('\n'), /only holds another bordered box/u);
assert.match((await check(pages.tabs)).join('\n'), /8px below it, not 24/u);
assert.match((await check(pages.loose)).join('\n'), /outside a TabPanel/u);
// A selected item that looks like the rest fails.
await page.setContent(`<body style="margin:0"><main><ul style="list-style:none"><li><button class="selectable" aria-pressed="true" style="border:0;background:#eee">a</button></li><li><button class="selectable" aria-pressed="false" style="border:0;background:#eee">b</button></li></ul></main></body>`);
assert.match((await layoutProblems(page)).join('\n'), /looks like the rest of its list/u);

// The long-text fixture: an unbroken 500-character name wraps (fails) or ends in an ellipsis (passes).
const long = lengthened({ name: 'press', id: 'p1' });
assert.equal(long.name.length, 500);
assert.equal(long.id, 'p1');
const word = long.name;
await page.setContent(`<body style="margin:0"><main><div style="width:300px;overflow-wrap:anywhere">${word}</div></main></body>`);
assert.match((await longTextProblems(page)).join('\n'), /wraps mid-word/u);
await page.setContent(`<body style="margin:0"><main><div style="width:300px"><span style="display:block;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">${word}</span></div></main></body>`);
assert.deepEqual(await longTextProblems(page), []);
await browser.close();
console.log('layout and long-text checks passed');
