// A small accessibility check for component tests: every control and landmark has a name,
// ids are unique, icons are hidden from assistive technology, nothing is tab-trapped.
import { computeAccessibleName } from 'dom-accessibility-api';
import { expect } from 'vitest';

const named = 'button, a[href], input, select, textarea, nav, section[aria-label], [role="dialog"], [role="alert"], table';

export function expectAccessible(root: HTMLElement) {
  for (const element of root.querySelectorAll<HTMLElement>(named)) {
    const name = element.tagName === 'TABLE' ? (element.querySelector('caption')?.textContent ?? '') : computeAccessibleName(element);
    expect(name.trim(), `${element.outerHTML.slice(0, 120)} has no accessible name`).not.toBe('');
  }
  const ids = [...root.querySelectorAll('[id]')].map((e) => e.id);
  expect(new Set(ids).size, 'ids are unique').toBe(ids.length);
  // An icon is hidden; a picture is a named image; an interactive figure (a graph whose boxes
  // are buttons) is a named group, so its buttons stay reachable.
  for (const svg of root.querySelectorAll('svg')) {
    const role = svg.getAttribute('role');
    const labelled = (svg.getAttribute('aria-label') ?? '').trim() !== '';
    expect(svg.getAttribute('aria-hidden') === 'true' || role === 'img' || (role === 'group' && labelled)).toBe(true);
  }
  for (const element of root.querySelectorAll('[tabindex]')) {
    expect(Number(element.getAttribute('tabindex'))).toBeLessThanOrEqual(0);
  }
}
