import { describe, expect, it } from 'vitest';
import { CONTRACT, LIMITS, catalogue, fromVisualiser, manifest, rateLimiter } from './contract';

const good = {
  id: 'trend', version: '1.0.0', title: 'Trend', publisher: 'Kyubi', contract: CONTRACT,
  takes: ['time_series'], settings: [{ id: 'band', label: 'Show min and max', kind: 'boolean', default: true }],
  network: false, entry: 'index.html', sha256: 'a'.repeat(64),
};

describe('the visualiser contract', () => {
  it('accepts a manifest exactly as the contract allows', () => {
    expect(manifest(good)?.takes).toEqual(['time_series']);
  });
  it('refuses a manifest that asks for more than the contract gives', () => {
    for (const bad of [
      { ...good, contract: 'visualiser-v2' },
      { ...good, takes: ['log'] },
      { ...good, takes: [] },
      { ...good, id: '../../etc' },
      { ...good, entry: '../index.html' },
      { ...good, entry: 'https://elsewhere.example/x.html' },
      { ...good, sha256: 'not-a-digest' },
      { ...good, title: 'a\u0000b' },
      { ...good, title: 'x'.repeat(LIMITS.textChars + 1) },
      { ...good, network: 'yes' },
      { ...good, extra: 1 },
      { ...good, settings: [{ id: 'x', label: 'X', kind: 'script', default: 'alert(1)' }] },
      { ...good, settings: [{ id: 'x', label: 'X', kind: 'choice', options: ['a'], default: 'b' }] },
      null, 'trend', [],
    ]) {
      expect(manifest(bad), JSON.stringify(bad)).toBeNull();
    }
  });
  it('keeps the good entries of a catalogue and drops bad or repeated ones', () => {
    const table = { ...good, id: 'table', takes: ['latest_table'] };
    expect(catalogue({ contract: CONTRACT, visualisers: [good, { ...good, takes: ['log'] }, table, good] }).map((m) => m.id)).toEqual(['trend', 'table']);
    expect(catalogue({ contract: 'other', visualisers: [good] })).toEqual([]);
    expect(catalogue('rubbish')).toEqual([]);
  });
  it('takes only well-formed messages for data the visualiser declared', () => {
    const m = manifest(good);
    if (m === null) { throw new Error('manifest'); }
    expect(fromVisualiser({ kyubi: CONTRACT, type: 'ready' }, m)).toEqual({ kyubi: CONTRACT, type: 'ready' });
    expect(fromVisualiser({ kyubi: CONTRACT, type: 'request', request: 3, take: 'time_series' }, m)?.type).toBe('request');
    for (const bad of [
      { kyubi: CONTRACT, type: 'request', request: 3, take: 'latest_table' }, // not declared
      { kyubi: CONTRACT, type: 'request', request: -1, take: 'time_series' },
      { kyubi: CONTRACT, type: 'request', request: 1.5, take: 'time_series' },
      { kyubi: CONTRACT, type: 'request', request: 3, take: 'time_series', signals: ['other'] }, // extra field
      { kyubi: CONTRACT, type: 'navigate', to: 'https://elsewhere.example' },
      { kyubi: 'visualiser-v0', type: 'ready' },
      { kyubi: CONTRACT, type: 'ready', padding: 'x'.repeat(LIMITS.messageChars) },
      'ready', null,
    ]) {
      expect(fromVisualiser(bad, m), JSON.stringify(bad).slice(0, 80)).toBeNull();
    }
    const circular: Record<string, unknown> = { kyubi: CONTRACT, type: 'ready' };
    circular.self = circular;
    expect(fromVisualiser(circular, m)).toBeNull();
  });
  it('lets through at most the set number of messages a second', () => {
    let now = 0;
    const allow = rateLimiter(LIMITS.messagesPerSecond, () => now);
    const passed = Array.from({ length: 1000 }, () => allow()).filter(Boolean).length;
    expect(passed).toBe(LIMITS.messagesPerSecond);
    now = 1000;
    expect(allow()).toBe(true);
  });
});
