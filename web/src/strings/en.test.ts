import { describe, expect, it } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { en } from './en';

describe('operator numbers and words', () => {
  it('shows human storage magnitudes instead of ungrouped byte counts', () => {
    expect(en.r2.storage(2 ** 20, 2 ** 30)).toBe('1 MB of 1 GB');
  });
  it('uses singular fault and warning counts without inventing signatures', () => {
    expect(en.r2.siteSummary(1, 1, 0)).toBe('1 site. 1 fault, 0 warnings.');
    expect(en.r3.more(1, 1, 1)).toBe('Show 1 more: 1 fault, 1 warning');
  });
  it('uses singular machine, place and measure counts', () => {
    expect(en.r3.machines(1, 1)).toBe('1 machine in 1 place');
    expect(en.r2.measures(1)).toBe('1 measure');
    expect(en.r2.measures(2)).toBe('2 measures');
  });
  it('uses singular source and tag counts everywhere they describe one item', () => {
    expect(en.r2.summary(1, 1)).toBe('1 source, 1 stopped.');
    expect(en.r2.sourceSubtitle(1, 'Simulator')).toBe('1 tag, read with Simulator');
    expect(en.home.unsure(1)).toBe('1 tag Kyubi is not sure of');
  });
});

describe('only what Kyubi has', () => {
  it('reserves unavailable wording for missing machine data and unreadable setup comparisons', () => {
    const text = readFileSync(join(import.meta.dirname, 'en.ts'), 'utf8');
    const other = text.replace(en.model.machineTabs.unavailable, '')
      .replace(en.setup.priorUnavailable, '')
      .replace(en.setup.adapterComparisonUnavailable, '');
    expect(other).not.toMatch(/not available|in this version/iu);
  });
});

describe('one word per concept', () => {
  it('says Sign out and Sealed log everywhere, never Log out or Kept for them', () => {
    expect(en.settings.logout).toBe('Sign out');
    expect(en.login.logout).toBe(en.settings.logout);
    const text = readFileSync(join(import.meta.dirname, 'en.ts'), 'utf8');
    expect(text).not.toMatch(/Log out/u);
    expect(en.site.tabs.kept).toBe(en.site.log);
    expect(en.source.kept.log).toBe(en.site.log);
  });
});
