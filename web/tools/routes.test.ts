// Every screen the app routes to is opened by at least one browser spec (cypress/e2e): a new
// screen without one fails here, before it ships untested in a browser.
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const web = join(import.meta.dirname, '..');
const registry = readFileSync(join(web, 'src', 'app', 'registry.tsx'), 'utf8');
const routes = [...registry.matchAll(/route: '(#\/[^']*)'/g)].map((m) => m[1] ?? '');
const specs = readdirSync(join(web, 'cypress', 'e2e')).filter((name) => name.endsWith('.cy.ts')).map((name) => readFileSync(join(web, 'cypress', 'e2e', name), 'utf8')).join('\n');

/** A spec opens `route` when it names it as a whole address: `/#/site'`, `/#/site?…`, `'#/'`. */
function opened(route: string): boolean {
  const escaped = route.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  return new RegExp(`${escaped}(['"\`?]|$)`, 'm').test(specs);
}

describe('Browser specs', () => {
  it('the registry lists the screens', () => {
    expect(routes.length).toBeGreaterThan(5);
  });

  it.each(routes)('a browser spec opens %s', (route) => {
    expect(opened(route), `no cypress/e2e spec opens ${route}`).toBe(true);
  });
});
