import { describe, expect, it } from 'vitest';
import type { DestinationView } from '../api/types';
import { en } from '../strings/en';
import { sideSummary, outputEnd } from '../features/site/flow';
import { allWorking, counts, outputLive } from './liveState';

const NOW = 1_800_000_000_000;
const STALE = 15_000;
const output = (over: Partial<DestinationView>): DestinationView => ({ id: 'out', profile: { adapter: 'sender', version: '1', protocol: 'MQTT', address: null, tags: 0, enabled: true, presentation: null }, state: 'up', cause: null, at_ms: NOW - 1_000, backlog: 0, down_since_ms: null, ...over });

describe('one honest state model (UX-01)', () => {
  it('an output sends only from a fresh delivery; never started or never delivered is not known; off is off', () => {
    expect(outputLive(output({}), NOW, STALE)).toBe('flowing');
    expect(outputLive(output({ at_ms: NOW - 60_000 }), NOW, STALE)).toBe('stale');
    expect(outputLive(output({ at_ms: null }), NOW, STALE)).toBe('unknown');
    expect(outputLive(output({ state: null }), NOW, STALE)).toBe('unknown');
    expect(outputLive(output({ backlog: 30 }), NOW, STALE)).toBe('stale');
    expect(outputLive(output({ cause: 'refused' }), NOW, STALE)).toBe('down');
    expect(outputLive(output({ profile: { ...output({}).profile, enabled: false } }), NOW, STALE)).toBe('off');
  });
  it('a held output is held, with its own words, never failing nor working', () => {
    const held = output({ state: 'held', cause: 'signed on sql-context@3; this version has sql-context@2: re-sign', at_ms: null, backlog: null });
    expect(outputLive(held, NOW, STALE)).toBe('held');
    const end = outputEnd(held, NOW, STALE);
    expect(end.state).toBe('held');
    expect(sideSummary([end, outputEnd(output({}), NOW, STALE)])).toBe(en.site.held(1));
    expect(en.site.states.held).toBe('held until fixed');
    expect(allWorking(counts(['flowing', 'held']))).toBe(false);
  });
  it('a side is "all working" only when every one flows: one not known says so', () => {
    const working = outputEnd(output({}), NOW, STALE);
    const unknown = outputEnd(output({ at_ms: null }), NOW, STALE);
    expect(sideSummary([working])).toBe(en.site.allWell);
    expect(sideSummary([working, unknown])).toBe(en.site.notKnown(1));
    expect(allWorking(counts(['flowing', 'off']))).toBe(false);
    expect(allWorking(counts([]))).toBe(false);
  });
});
