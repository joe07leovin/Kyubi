import { describe, expect, it } from 'vitest';
import { en } from './en';

/** Every word the screens show, functions called with sample values. */
function texts(value: unknown): string[] {
  if (typeof value === 'string') { return [value]; }
  if (typeof value === 'function') {
    try { return texts(Reflect.apply(value, undefined, ['x', 1, 'in'])); } catch { return []; }
  }
  if (value !== null && typeof value === 'object') { return Object.values(value).flatMap(texts); }
  return [];
}

describe('The screens speak to operators', () => {
  it('avoid shell commands and reserve the unavailable message for machine tabs', () => {
    const all = texts(en);
    expect(all.length).toBeGreaterThan(100);
    expect(all.filter((s) => /\bkyubi [a-z][a-z-]+ [a-z-]+/u.test(s))).toEqual([]);
    expect(all.filter((s) => /not available in this version/iu.test(s))).toEqual([en.model.machineTabs.unavailable]);
  });
});
