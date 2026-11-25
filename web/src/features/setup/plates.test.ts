// Owner 2026-11-23: every titled region of a set-up step is a panel plate. A step's region title
// (h3) is a plate's title, so no titled region is drawn loose on the page.
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const here = import.meta.dirname;
const steps = readdirSync(here).filter((f) => f.endsWith('.tsx') && !f.includes('.test.'));

describe('set-up steps', () => {
  it.each(steps)('%s titles its regions only as plates', (file) => {
    const text = readFileSync(join(here, file), 'utf8');
    for (const heading of text.match(/<h3\b[^>]*>/gu) ?? []) {
      expect(heading, `${file}: ${heading}`).toContain('plate-title');
    }
  });
});
