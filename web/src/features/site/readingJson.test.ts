import { describe, expect, it } from 'vitest';
import { Refused } from '../../api/client';
import { en } from '../../strings/en';
import { refusedReason } from '../../visualisers/Slot';
import { sourceJson } from './Readings';

describe('a source\'s own reading JSON', () => {
  it('shows the value and the status flags, the raw text kept for Show raw', () => {
    const raw = '{"key":"CSGroup/Edge1/Temp","status":["no_birth_seen"],"value":4.09}';
    expect(sourceJson(raw)).toEqual({ value: '4.09', unit: null, flags: ['no_birth_seen'], raw });
    expect(sourceJson('4.09')).toBeNull();
    expect(sourceJson('{not json')).toBeNull();
    expect(sourceJson(null)).toBeNull();
  });
});

describe('a trend that cannot be drawn says what is true', () => {
  it('a signal with only raw readings is not "did not answer"', () => {
    expect(refusedReason(new Refused('not_found'))).toBe(en.visualisers.stillRaw);
    expect(refusedReason(new Error('network'))).toBe(en.visualisers.noAnswer);
  });
});
