// What ships with Kyubi (its settings, its connectors' cards and set-up files, its packs) holds no
// generated test data: the screenshot tool's EXAMPLE packs and connectors live in tools/ only.
import { readdir, readFile, stat } from 'node:fs/promises';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const root = join(import.meta.dirname, '..', '..');

async function files(dir: string): Promise<string[]> {
  const entries = await readdir(dir, { withFileTypes: true });
  const paths = await Promise.all(entries.map(async (entry) => {
    const path = join(dir, entry.name);
    const directory = entry.isDirectory() || (entry.isSymbolicLink() && (await stat(path)).isDirectory());
    return directory ? files(path) : [path];
  }));
  return paths.flat();
}

describe('shipped data', () => {
  it('names no generated EXAMPLE pack or connector', async () => {
    const shipped = (await Promise.all([files(join(root, 'config')), files(join(root, 'connectors'))]))
      .flat().filter((f) => /\.(toml|json)$/u.test(f));
    expect(shipped.length).toBeGreaterThan(0);
    await Promise.all(shipped.map(async (path) => {
      const text = await readFile(path, 'utf8');
      expect(text, path).not.toContain('native-example-');
      expect(text, path).not.toMatch(/· EXAMPLE/u);
    }));
  });
});
