// What ships with Kyubi (its settings, its connectors' cards and set-up files, its packs) holds no
// generated test data: the screenshot tool's EXAMPLE packs and connectors live in tools/ only.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const root = join(import.meta.dirname, '..', '..');

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? files(path) : [path];
  });
}

describe('shipped data', () => {
  it('names no generated EXAMPLE pack or connector', () => {
    const shipped = [...files(join(root, 'config')), ...files(join(root, 'connectors'))].filter((f) => /\.(toml|json)$/u.test(f));
    expect(shipped.length).toBeGreaterThan(0);
    for (const path of shipped) {
      const text = readFileSync(path, 'utf8');
      expect(text, path).not.toContain('native-example-');
      expect(text, path).not.toMatch(/· EXAMPLE/u);
    }
  });
});
