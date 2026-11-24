// One way to show a state (owner 2026-11-22): a part's ground is tinted through data-tone, set only
// by components/State.tsx; the tints live only in [data-tone] rules (and the error line under a
// field). No state class (`band-fault`, `row-warn`, ...) and no hand-written data-tone attribute.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

const src = join(import.meta.dirname, '..', 'src');
function files(dir: string, ext: RegExp): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? files(path, ext) : ext.test(name) && !name.includes('.test.') ? [path] : [];
  });
}
const tsx = files(src, /\.tsx?$/u).map((path) => ({ file: relative(src, path).split('\\').join('/'), text: readFileSync(path, 'utf8') }));
const css = readFileSync(join(src, 'styles', 'app.css'), 'utf8');

describe('States', () => {
  it('only State.tsx writes data-tone', () => {
    expect(tsx.filter((s) => s.text.includes('data-tone') && s.file !== 'components/State.tsx').map((s) => s.file)).toEqual([]);
  });

  it('no part names a state in a class', () => {
    const named = /\b(band|row)-(fault|warn|ok|error|warning)\b|`(band|row)-\$\{/u;
    expect(tsx.filter((s) => named.test(s.text)).map((s) => s.file)).toEqual([]);
    expect(named.test(css)).toBe(false);
  });

  it('the tints are used only by [data-tone] rules and the field error line', () => {
    const misplaced = [...css.matchAll(/([^{}]+)\{[^}]*var\(--tint-[a-z]+\)[^}]*\}/gu)]
      .map((m) => (m[1] ?? '').trim())
      .filter((selector) => !selector.includes('[data-tone') && selector !== '.field-problem');
    expect(misplaced).toEqual([]);
  });
});
