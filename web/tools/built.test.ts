// The built app makes no request outside Kyubi. Every absolute address in the built files is
// listed; only XML namespace names and React's error-page text (never fetched) are allowed.
// Run after `npm run build`; a missing build fails rather than passing empty.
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
  it('ships the three local font families and their upstream licence notices', () => {
    expect(built.filter((path) => path.endsWith('.ttf'))).toHaveLength(3);
    for (const family of ['jost', 'atkinsonhyperlegiblenext', 'atkinsonhyperlegiblemono']) {
      expect(readFileSync(join(import.meta.dirname, '..', 'src/fonts', family, 'OFL.txt'), 'utf8')).toContain('SIL OPEN FONT LICENSE');
    }
    expect(readFileSync(join(import.meta.dirname, '..', 'src/fonts/NOTICE.md'), 'utf8')).toContain('SHA-256');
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
});
