// @vitest-environment node
// Deliberate bad examples prove the design rules fail; the normal lint checks real files.
import { describe, expect, it } from 'vitest';
import stylelint from 'stylelint';
import { join } from 'node:path';

const root = join(import.meta.dirname, '..');
async function warnings(code: string, file = 'app.css') {
  const result = await stylelint.lint({ code, codeFilename: join(root, 'src/styles', file), configFile: join(root, 'stylelint.config.mjs') });
  return result.results.flatMap((entry) => entry.warnings.map((warning) => warning.rule));
}

describe('design rules refuse regressions', () => {
  it('refuses raw colours and pixel values outside tokens, not inside the theme', async () => {
    const bad = await warnings('a { color: #ffffff; padding: 17px; }');
    expect(bad).toContain('color-no-hex');
    expect(bad).toContain('unit-disallowed-list');
    expect(await warnings(':root { --bg-canvas: #ffffff; --row: 48px; }', 'tokens.css')).toEqual([]);
  });
  it('refuses layout transitions, all transitions and layout keyframes', async () => {
    for (const code of ['a { transition: all 1s; }', 'a { transition: width 1s; }', '@keyframes wrong { to { margin: 1em; } }']) {
      expect(await warnings(code)).toContain('kyubi/motion');
    }
  });
  it('requires shared focus-visible outlines for every interactive element', async () => {
    expect(await warnings('button:hover { opacity: 1; }')).toContain('kyubi/interactive-focus');
    expect(await warnings(':where(button, a[href], summary, input, select, textarea):focus-visible { outline: var(--focus) solid var(--accent-primary); }')).toEqual([]);
  });
});
