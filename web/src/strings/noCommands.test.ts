// An operator screen never tells a person to type a command: what they need is on the screen.
// The one exception is the first run's code, made on the box itself before any account exists
// (`kyubi first-run …`), listed in packages-after-first-run (removed, in git history).
import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const here = dirname(fileURLToPath(import.meta.url));

describe('the screens\' words', () => {
  it('name no kyubi command but the first run\'s own', () => {
    const text = readFileSync(join(here, 'en.ts'), 'utf8');
    const commands = [...text.matchAll(/\bkyubi [a-z][a-z-]*/g)].map((m) => m[0]);
    expect(commands.filter((c) => c !== 'kyubi first-run')).toEqual([]);
  });
  it('carry no internal protocol or program name (kokonoe) to the person', () => {
    expect(readFileSync(join(here, 'en.ts'), 'utf8').toLowerCase()).not.toContain('kokonoe');
  });
});
