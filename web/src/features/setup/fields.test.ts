import { describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { inWords, isFileField, isListField, lineProblems, linesOf, plainLabel } from './ConnectionStep';

const t = en.setup;
const text = (label: string, help: string) => ({ id: 'x', label, help, required: false, max_bytes: 64, kind: { type: 'text' as const }, default: null, draft: null });

describe('source form fields, by what the package says they are', () => {
  it('writes durations in words, in the largest whole unit', () => {
    expect(inWords(60_000)).toBe(t.duration(1, 'min'));
    expect(inWords(86_400_000)).toBe(t.duration(24, 'h'));
    expect(inWords(1500)).toBe(t.duration(1500, 'ms'));
    expect(inWords(0)).toBe(t.duration(0, 'ms'));
  });
  it('takes a JSON array one entry per line and says which line is wrong', () => {
    expect(isListField(text('Topic filters', 'JSON array; never # or $SYS'))).toBe(true);
    expect(linesOf('["spBv1.0/a/#","plant/+"]')).toEqual(['spBv1.0/a/#', 'plant/+']);
    expect(lineProblems(['a', ' b', 'a', ''])).toEqual([t.lineProblem(2, t.lineSpaces), t.lineProblem(3, t.lineTwice), t.lineProblem(4, t.lineEmpty)]);
  });
  it('uploads files the package reads as PEM, and names secrets plainly', () => {
    expect(isFileField(text('Broker CA file', 'PEM certificate(s) that sign the broker'))).toBe(true);
    expect(isFileField(text('Address', 'On the plant network'))).toBe(false);
    expect(plainLabel('User name reference')).toBe('User name');
    expect(plainLabel('Password reference')).toBe('Password');
  });
});
