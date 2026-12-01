// @vitest-environment node
// The owner-approved design standard supplies every colour, including the chart categories.
// Stylelint checks stylesheets; this also covers TypeScript and the token file itself.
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
const start = doc.indexOf('## Kyubi and Nexo design standard');
const end = doc.indexOf('\n## ', start + 1);
const listed = colours(doc.slice(start, end === -1 ? undefined : end));
const tokens = readFileSync(join(web, 'src/styles/tokens.css'), 'utf8');

function colours(text: string): Set<string> {
  return new Set((text.match(HEX) ?? []).map((hex) => hex.toLowerCase()));
}

describe('the palette', () => {
  it('defines exactly the colours listed in the design standard', () => {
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
