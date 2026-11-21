// @vitest-environment node
// The palette is the design system's, exactly (owner 2026-11-20): tokens.css holds every colour
// docs/designs/kyubi-design-system.md lists and no other (the chart-only --cat-* aside), and no
// source file outside tokens.css writes a colour at all. Stylelint refuses raw colours in the
// other stylesheets; this also covers TypeScript and the token file itself.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const web = join(import.meta.dirname, '..');
const HEX = /#[0-9a-f]{6}\b|#[0-9a-f]{3}\b/gi;
const FUNCTION = /\b(?:rgba?|hsla?|oklch|color-mix)\(/i;

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? files(path) : [path];
  });
}

const doc = readFileSync(join(web, '..', 'docs/designs/kyubi-design-system.md'), 'utf8');
const tokensSection = doc.slice(doc.indexOf('## Tokens'), doc.indexOf('## Layout and components'));
const listed = new Set((tokensSection.match(HEX) ?? []).map((h) => h.toLowerCase()));
const tokens = readFileSync(join(web, 'src/styles/tokens.css'), 'utf8');

/** Every colour a token file defines, the chart-only categories aside. */
function colours(text: string): Set<string> {
  const defined = new Set<string>();
  for (const line of text.split('\n')) {
    if (/^\s*--cat-\d:/.test(line)) { continue; }
    for (const hex of line.match(HEX) ?? []) { defined.add(hex.toLowerCase()); }
  }
  return defined;
}

describe('the palette', () => {
  it('defines exactly the colours the design system lists, plus the chart-only categories', () => {
    const defined = colours(tokens);
    expect(listed.size).toBeGreaterThan(0);
    expect([...defined].filter((hex) => !listed.has(hex)), 'colours not in the design system').toEqual([]);
    expect([...listed].filter((hex) => !defined.has(hex)), 'design-system colours missing from tokens.css').toEqual([]);
    expect(FUNCTION.test(tokens), 'rgb(), hsl() or a colour mix in tokens.css').toBe(false);
  });

  it('keeps every colour in tokens.css: no raw colour anywhere else in the source', () => {
    const offenders = files(join(web, 'src'))
      .filter((path) => /\.(tsx?|css)$/.test(path) && !path.endsWith('tokens.css') && !/\.test\.tsx?$/.test(path) && !path.includes('/test/'))
      .filter((path) => { const text = readFileSync(path, 'utf8'); return (text.match(HEX) ?? []).length > 0 || FUNCTION.test(text); });
    expect(offenders).toEqual([]);
  });

  it('refuses a colour outside the list', () => {
    const forged = tokens.replace('--signal: #d0342c;', '--signal: #e0342c;');
    expect([...colours(forged)].filter((hex) => !listed.has(hex))).toEqual(['#e0342c']);
  });
});
