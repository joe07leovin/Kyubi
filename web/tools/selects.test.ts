// One select (owner 2026-11-25): every select on the screens is components/Select.tsx, styled only
// under its .select-box. A raw <select> in a screen, or a stylesheet rule that styles the select
// element itself (outside the shared :where() resets and states), fails here.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

const src = join(import.meta.dirname, '..', 'src');
const OWNER = 'components/Select.tsx';

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? files(path) : /\.tsx?$/u.test(name) && !/\.test\.tsx?$/u.test(name) ? [path] : [];
  });
}

/** The files, other than Select.tsx, that write a raw <select>. */
export function rawSelects(sources: readonly { readonly file: string; readonly text: string }[]): string[] {
  return sources.filter((s) => s.file !== OWNER && /<select[\s>/]/u.test(s.text)).map((s) => s.file);
}

/** The rules that style the select element by its tag; the shared :where() lists do not count. */
export function rawSelectRules(css: string): string[] {
  const plain = css.replace(/\/\*[\s\S]*?\*\//gu, '');
  return [...plain.matchAll(/([^{}@;]+)\{/gu)]
    .map((m) => (m[1] ?? '').trim())
    .filter((selector) => /(^|[\s>+~,(])select(?![\w-])/u.test(selector.replace(/:where\([^)]*\)/gu, '')));
}

const sources = files(src).map((path) => ({ file: relative(src, path).split('\\').join('/'), text: readFileSync(path, 'utf8') }));
const sheets = readdirSync(join(src, 'styles')).filter((n) => n.endsWith('.css')).map((n) => readFileSync(join(src, 'styles', n), 'utf8'));

describe('Selects', () => {
  it('only Select.tsx writes a <select>', () => {
    expect(rawSelects(sources)).toEqual([]);
  });

  it('no stylesheet styles the select element outside the shared class', () => {
    expect(sheets.flatMap(rawSelectRules)).toEqual([]);
  });

  // What breaks (rules.md 14): the guard itself is shown to catch a raw select.
  it('catches a raw <select> in a screen, and not the one in Select.tsx', () => {
    const screen = { file: 'features/site/Sneaky.tsx', text: 'return <select id="x" value={v}><option /></select>;' };
    const bare = { file: 'features/site/Bare.tsx', text: 'return <select>{options}</select>;' };
    const owner = { file: OWNER, text: '<select {...rest} />' };
    const fine = { file: 'features/site/Fine.tsx', text: '<Select id="x" /> <button className="node-select" />' };
    expect(rawSelects([screen, bare, owner, fine])).toEqual(['features/site/Sneaky.tsx', 'features/site/Bare.tsx']);
  });

  it('catches CSS that styles the select element, not the shared class or resets', () => {
    expect(rawSelectRules('.trend-add select { max-width: 100%; }')).toEqual(['.trend-add select']);
    expect(rawSelectRules('button,\ninput,\nselect { font: inherit; }')).toHaveLength(1);
    expect(rawSelectRules('select:focus { outline: none; }')).toHaveLength(1);
    expect(rawSelectRules(':where(input, select):focus-visible { outline: 0; } .select-box > .select { padding: 0; } .node-select { gap: 0; } @media (x) { .a { b: c; } }')).toEqual([]);
  });
});
