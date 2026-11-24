// The layout check every screenshot passes (owner 2026-11-23, "STOP the recurrence"): run on the
// page as it is shot. A failing screen fails the run.
//  1. No two sibling boxes (cards, rows, panels: anything with its own border or ground) touch:
//     at least --space-1 (4px) between them.
//  2. No text within 8px of the border of the box it sits in (panels, cards, rows; not controls,
//     chips or badges, which have their own padding).
//  3. Nothing wider than the viewport: the page never scrolls sideways.
//  4. A tab bar and its content are exactly --space-4 (24px) apart, and every screen tab bar is
//     a TabPanel (owner 2026-11-23).
//  5. At most two bordered containers nested (plate > item): a bordered box whose only child is
//     another bordered box fails, and so does a third bordered level (controls aside).
//  6. In every list a person picks from, the selected item's ground differs from the rest's.
export const GAP = 4;
export const TAB_GAP = 24;
export const TEXT_ROOM = 8;

/** The problems on the page now, each one line naming the element. Empty when it is clean. */
export async function layoutProblems(page) {
  return page.evaluate(({ GAP, TEXT_ROOM, TAB_GAP }) => {
    const problems = [];
    const doc = document.documentElement;
    if (doc.scrollWidth > doc.clientWidth + 1) {
      problems.push(`the page is ${doc.scrollWidth - doc.clientWidth}px wider than the window`);
    }
    const SKIP = 'table, thead, tbody, tr, td, th, svg, iframe, .view-tabs, .seg, .sr-only, nav, .top-bar, .rail, option, select, input, textarea, button.chip-x, .chip, .mark, .tab-count, .switch, details > summary';
    const CONTROL = 'button, a, input, select, textarea, label, .chip, .badge, .status-badge, .mark, summary, code, .btn, .btn-2';
    const visible = (el) => { const r = el.getBoundingClientRect(); return r.width > 0 && r.height > 0 && getComputedStyle(el).visibility !== 'hidden'; };
    const bordered = (s) => ['Top', 'Right', 'Bottom', 'Left'].filter((side) => parseFloat(s[`border${side}Width`]) > 0 && s[`border${side}Style`] !== 'none').length >= 3;
    const ground = (el) => {
      const s = getComputedStyle(el);
      const mine = s.backgroundColor;
      if (mine === 'rgba(0, 0, 0, 0)' || mine === 'transparent') { return false; }
      let up = el.parentElement;
      while (up !== null) {
        const theirs = getComputedStyle(up).backgroundColor;
        if (theirs !== 'rgba(0, 0, 0, 0)' && theirs !== 'transparent') { return theirs !== mine; }
        up = up.parentElement;
      }
      return true;
    };
    const boxed = (el) => {
      if (!visible(el) || el.closest(SKIP) !== null) { return false; }
      const s = getComputedStyle(el);
      if (s.display.startsWith('inline') || s.position === 'absolute' || s.position === 'fixed') { return false; }
      const r = el.getBoundingClientRect();
      return r.height >= 24 && (bordered(s) || ground(el));
    };
    const name = (el) => {
      const cls = typeof el.className === 'string' && el.className !== '' ? `.${el.className.trim().split(/\s+/u).join('.')}` : '';
      const label = el.getAttribute('aria-label') ?? (el.textContent ?? '').trim().slice(0, 30);
      return `${el.tagName.toLowerCase()}${cls} "${label}"`;
    };
    const main = document.querySelector('main') ?? document.body;
    const all = [...main.querySelectorAll('*')];
    // 1. Sibling boxes that touch.
    for (const parent of [main, ...all]) {
      const kids = [...parent.children].filter(boxed);
      for (let i = 0; i < kids.length; i += 1) {
        for (let j = i + 1; j < kids.length; j += 1) {
          const a = kids[i].getBoundingClientRect();
          const b = kids[j].getBoundingClientRect();
          const xOverlap = Math.min(a.right, b.right) - Math.max(a.left, b.left);
          const yOverlap = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
          const vertical = xOverlap > 1 ? Math.max(b.top - a.bottom, a.top - b.bottom) : Infinity;
          const horizontal = yOverlap > 1 ? Math.max(b.left - a.right, a.left - b.right) : Infinity;
          const gap = Math.min(vertical, horizontal);
          if (gap < GAP - 0.5 && gap > -1) {
            problems.push(`${name(kids[i])} and ${name(kids[j])} are ${Math.round(gap)}px apart`);
          }
        }
      }
    }
    // 2. Text too close to the border of its box.
    for (const box of all.filter((el) => boxed(el) && el.closest(CONTROL) === null && bordered(getComputedStyle(el)))) {
      const r = box.getBoundingClientRect();
      if (r.width < 120 || r.height < 40) { continue; }
      const walker = document.createTreeWalker(box, NodeFilter.SHOW_TEXT);
      for (let node = walker.nextNode(); node !== null; node = walker.nextNode()) {
        if ((node.textContent ?? '').trim() === '') { continue; }
        const holder = node.parentElement;
        if (holder === null || holder.closest(CONTROL) !== null || holder.closest(SKIP) !== null || !visible(holder)) { continue; }
        // Only text whose nearest box is this one.
        let near = holder;
        while (near !== box && near !== null && !boxed(near)) { near = near.parentElement; }
        if (near !== box) { continue; }
        // Text a scrolling window clips (rows scrolled out of a list) is not on screen.
        let clip = null;
        for (let up = holder; up !== null && up !== box; up = up.parentElement) {
          if (['auto', 'scroll'].includes(getComputedStyle(up).overflowY)) { clip = up.getBoundingClientRect(); break; }
        }
        const range = document.createRange();
        range.selectNodeContents(node);
        for (const t of range.getClientRects()) {
          if (clip !== null && (t.bottom <= clip.top || t.top >= clip.bottom)) { continue; }
          const room = Math.min(t.left - r.left, r.right - t.right, t.top - r.top, r.bottom - t.bottom);
          if (room < TEXT_ROOM - 0.5) {
            problems.push(`text "${(node.textContent ?? '').trim().slice(0, 30)}" is ${Math.round(room)}px from the border of ${name(box)}`);
            break;
          }
        }
      }
    }
    // 4. Tab bars: every screen tab bar in a TabPanel, its body exactly 24px under it.
    for (const tabs of main.querySelectorAll('.view-tabs')) {
      // A switch inside an open tab (a range, a view of the tags) is a tool, not a screen's tabs.
      if (!visible(tabs) || tabs.closest('.tab-body, .step-page') !== null) { continue; }
      const panel = tabs.parentElement;
      if (panel === null || !panel.classList.contains('tab-panel')) {
        problems.push(`${name(tabs)} is a tab bar outside a TabPanel`);
        continue;
      }
      const body = panel.querySelector(':scope > .tab-body');
      let first = body?.firstElementChild ?? null;
      while (first !== null && first.getBoundingClientRect().height === 0) { first = first.nextElementSibling; }
      if (first === null) { continue; }
      const gap = first.getBoundingClientRect().top - tabs.getBoundingClientRect().bottom;
      if (Math.abs(gap - TAB_GAP) > 1) {
        problems.push(`the content under ${name(tabs)} is ${Math.round(gap)}px below it, not ${TAB_GAP}`);
      }
    }
    // 5. Nested bordered boxes: no box whose only child is a box, and no third bordered level.
    const framed = (el) => boxed(el) && el.closest(CONTROL) === null && bordered(getComputedStyle(el));
    for (const box of all.filter(framed)) {
      const kids = [...box.children].filter(visible);
      if (kids.length === 1 && framed(kids[0])) {
        problems.push(`${name(box)} only holds another bordered box, ${name(kids[0])}`);
      }
      let depth = 1;
      for (let up = box.parentElement; up !== null && up !== main; up = up.parentElement) {
        if (framed(up)) { depth += 1; }
      }
      if (depth > 2) {
        problems.push(`${name(box)} is the ${depth}rd bordered box inside another`);
      }
    }
    // 6. Selected differs from rest.
    const PICKABLE = '.selectable, .pkg, .rule-row, .flow-end, button.version-row';
    const lists = new Set([...main.querySelectorAll(PICKABLE)].map((el) => el.closest('ul, ol, .stack, [role="group"], .adapter-grid') ?? el.parentElement));
    for (const list of lists) {
      if (list === null) { continue; }
      const items = [...list.querySelectorAll(PICKABLE)].filter(visible);
      const picked = items.find((el) => el.getAttribute('aria-pressed') === 'true');
      const rest = items.find((el) => el.getAttribute('aria-pressed') === 'false' && !el.hasAttribute('data-state-tint') && !el.hasAttribute('data-tone') && !el.matches(':hover'));
      if (picked !== undefined && rest !== undefined && getComputedStyle(picked).backgroundColor === getComputedStyle(rest).backgroundColor) {
        problems.push(`the selected ${name(picked)} looks like the rest of its list`);
      }
    }
    return [...new Set(problems)];
  }, { GAP, TEXT_ROOM, TAB_GAP });
}

/** Keys whose values a person reads as text (names, addresses, summaries): the long-text fixture
 * makes each of them this long, one unbroken word, the hardest case. */
export const LONG_KEYS = new Set(['label', 'name', 'summary', 'text', 'description', 'title', 'address', 'point', 'meaning', 'subject', 'sentence', 'note', 'purpose', 'cause', 'reason', 'detail', 'path', 'file', 'site_name', 'asked']);
export const LONG = 500;
export function lengthened(value, key = '') {
  if (typeof value === 'string') {
    return LONG_KEYS.has(key) && value !== '' ? `${value.replace(/\s+/gu, '-')}-${'x'.repeat(LONG)}`.slice(0, LONG) : value;
  }
  if (Array.isArray(value)) { return value.map((v) => lengthened(v, key)); }
  if (typeof value === 'object' && value !== null) {
    return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, lengthened(v, k)]));
  }
  return value;
}

/** With the long-text fixture: nothing wraps mid-word, overflows its box or widens the page. */
export async function longTextProblems(page) {
  return page.evaluate((LONG) => {
    const problems = [];
    const doc = document.documentElement;
    if (doc.scrollWidth > doc.clientWidth + 1) { problems.push(`the page is ${doc.scrollWidth - doc.clientWidth}px wider than the window`); }
    const main = document.querySelector('main') ?? document.body;
    const walker = document.createTreeWalker(main, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node !== null; node = walker.nextNode()) {
      const text = node.textContent ?? '';
      if (!text.includes('x'.repeat(40))) { continue; }
      const holder = node.parentElement;
      if (holder === null || holder.closest('svg, .sr-only, option, textarea, pre, code, details:not([open])') !== null) { continue; }
      const range = document.createRange();
      range.selectNodeContents(node);
      const lines = [...range.getClientRects()].filter((r) => r.width > 0);
      // A range can come back in pieces on one line: lines are counted by their tops.
      if (new Set(lines.map((r) => Math.round(r.top))).size > 1) { problems.push(`"${text.slice(0, 24)}…" wraps mid-word in ${holder.tagName.toLowerCase()}.${holder.className}`); continue; }
      // Overflowing a box that does not clip it.
      for (let box = holder; box !== null && box !== main; box = box.parentElement) {
        const s = getComputedStyle(box);
        if (s.overflowX !== 'visible' || s.display.startsWith('inline')) { if (s.overflowX !== 'visible') { break; } continue; }
        const outer = box.getBoundingClientRect();
        const inner = lines[0];
        if (inner !== undefined && (inner.right > outer.right + 1 || inner.left < outer.left - 1)) {
          problems.push(`"${text.slice(0, 24)}…" runs out of ${box.tagName.toLowerCase()}.${box.className}`);
          break;
        }
      }
    }
    return [...new Set(problems)];
  }, LONG);
}
