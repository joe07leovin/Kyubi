// The built app makes no request outside Kyubi. Every absolute address in the built files is
// listed; only XML namespace names and React's error-page text (never fetched) are allowed.
// Run after `npm run build`; a missing build fails rather than passing empty.
import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const dist = join(import.meta.dirname, '..', 'dist');
const notRequests = [/^https?:\/\/www\.w3\.org\//, /^https:\/\/react\.dev\/errors\/$/];

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? files(path) : [path];
  });
}

describe('the built app', () => {
  const built = files(dist);
  it('exists', () => {
    expect(built.some((f) => f.endsWith('index.html'))).toBe(true);
  });
  it('is the build of this commit (its pages name it in <meta name="kyubi-build">)', () => {
    const expected = process.env.KYUBI_BUILD_ID ?? execFileSync('git', ['rev-parse', 'HEAD'], { cwd: import.meta.dirname, encoding: 'utf8' }).trim();
    const page = readFileSync(join(dist, 'index.html'), 'utf8');
    expect(/<meta name="kyubi-build" content="([^"]*)">/.exec(page)?.[1]).toBe(expected);
  });
  it('ships the three local font families and their upstream licence notices', () => {
    expect(built.filter((path) => path.endsWith('.ttf'))).toHaveLength(3);
    for (const family of ['jost', 'atkinsonhyperlegiblenext', 'atkinsonhyperlegiblemono']) {
      expect(readFileSync(join(import.meta.dirname, '..', 'src/fonts', family, 'OFL.txt'), 'utf8')).toContain('SIL OPEN FONT LICENSE');
    }
    expect(readFileSync(join(import.meta.dirname, '..', 'src/fonts/NOTICE.md'), 'utf8')).toContain('SHA-256');
  });
  it('ships Jost, Atkinson Hyperlegible Next and its mono as files the built CSS references', () => {
    const css = built.filter((path) => path.endsWith('.css')).map((path) => readFileSync(path, 'utf8')).join('\n');
    for (const [family, file] of [['Jost', 'Jost_wght_'], ['Atkinson Hyperlegible Next', 'AtkinsonHyperlegibleNext_wght_'], ['Atkinson Hyperlegible Mono', 'AtkinsonHyperlegibleMono_wght_']] as const) {
      const font = built.find((path) => path.includes(file) && path.endsWith('.ttf'));
      expect(font, `${family} is not in dist`).toBeDefined();
      const name = font?.split(/[\\/]/).pop() ?? '';
      expect(css).toContain(`url(/assets/${name})`);
      expect(css).toMatch(new RegExp(`font-family:\\s*['"]?${family}['"]?`));
    }
    // The body and headings name the bundled faces first, so a system face is only a fallback.
    expect(css).toMatch(/--font-heading:\s*['"]?Jost/);
    expect(css).toMatch(/--font-body:\s*['"]?Atkinson Hyperlegible Next/);
  });
  it('names no address outside Kyubi', () => {
    const outside: string[] = [];
    for (const file of built.filter((path) => /\.(js|css|html)$/.test(path))) {
      const text = readFileSync(file, 'utf8');
      for (const match of text.matchAll(/(?:https?:)?\/\/[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+[^\s"'`)<>,]*/g)) {
        if (!notRequests.some((allowed) => allowed.test(match[0]))) {
          outside.push(`${file}: ${match[0]}`);
        }
      }
    }
    expect(outside).toEqual([]);
  });
  it('loads its script and style from the same origin only', () => {
    const html = readFileSync(join(dist, 'index.html'), 'utf8');
    for (const match of html.matchAll(/(?:src|href)="([^"]+)"/g)) {
      expect(match[1]?.startsWith('/assets/')).toBe(true);
    }
    expect(html).not.toMatch(/<style|\sstyle=|\son[a-z]+=/);
  });
  it('opens no other channel: no sockets, beacons or workers from outside', () => {
    for (const file of built.filter((f) => f.endsWith('.js'))) {
      const text = readFileSync(file, 'utf8');
      expect(text).not.toMatch(/new WebSocket|sendBeacon|EventSource\(|importScripts\(/);
    }
  });
  it('carries no generated test data (the screenshot tool\'s EXAMPLE packs never ship)', () => {
    for (const path of built.filter((f) => /\.(js|css|html)$/u.test(f))) {
      const text = readFileSync(path, 'utf8');
      expect(text, path).not.toContain('native-example-');
      expect(text, path).not.toMatch(/Pack \d+ · EXAMPLE/u);
    }
  });
});
