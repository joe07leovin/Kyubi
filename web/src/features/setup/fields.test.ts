import { describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { asList, inWords, isFileField, isListField, lineProblems, linesOf, plainLabel, sendable, typedLines } from './ConnectionStep';

const t = en.setup;
const text = (label: string, help: string) => ({ id: 'x', label, help, required: false, max_bytes: 64, kind: { type: 'text' as const }, default: null, draft: null, essential: null });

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
  it('reads Windows line ends and a pasted JSON array as entries, never as a space error', () => {
    expect(typedLines('spBv1.0/CSGroup/#\r\nplant/#\r\n')).toEqual(['spBv1.0/CSGroup/#', 'plant/#']);
    expect(typedLines('["spBv1.0/CSGroup/#"]')).toEqual(['spBv1.0/CSGroup/#']);
    expect(lineProblems(typedLines('["spBv1.0/CSGroup/#"]'))).toEqual([]);
    expect(lineProblems(typedLines('a\r\nb'))).toEqual([]);
  });
  it('sends every list field as the package JSON array, however it was typed or drafted', () => {
    expect(asList('spBv1.0/CSGroup/#\n plant/# \n\n')).toBe('["spBv1.0/CSGroup/#","plant/#"]');
    expect(asList('["a", " b "]')).toBe('["a","b"]');
    const topics = { ...text('Topic filters', 'JSON array; never # or $SYS'), id: 'topics' };
    expect(sendable([topics, { ...text('Host', ''), id: 'host' }], { topics: 'a\nb', host: 'x' })).toEqual({ topics: '["a","b"]', host: 'x' });
    // An array of objects is not typed as lines.
    expect(isListField({ ...text('Fields', 'JSON array of objects'), default: '[{"field":"t"}]' })).toBe(false);
  });
  it('writes, for every list field of every shipped adapter, exactly the JSON array that adapter ships and reads', () => {
    const root = join(import.meta.dirname, '..', '..', '..', '..', 'connectors');
    let checked = 0;
    for (const adapter of readdirSync(root)) {
      let file: string;
      try { file = readFileSync(join(root, adapter, 'setup.toml'), 'utf8'); } catch { continue; }
      for (const block of file.split('[[fields]]').slice(1)) {
        const help = /^help = "((?:[^"\\]|\\.)*)"/mu.exec(block)?.[1];
        const raw = /^default = ("(?:[^"\\]|\\.)*")/mu.exec(block)?.[1];
        if (help === undefined || raw === undefined) { continue; }
        const shipped = String(JSON.parse(raw));
        const field = { ...text('List', String(JSON.parse(`"${help}"`))), default: shipped };
        if (!isListField(field)) { continue; }
        // What a person sees (one per line) and what the form sends back, on Windows too.
        const lines = linesOf(shipped);
        expect(asList(lines.join('\r\n')), adapter).toBe(JSON.stringify(JSON.parse(shipped)));
        expect(lineProblems(typedLines(lines.join('\r\n'))), adapter).toEqual([]);
        checked += 1;
      }
    }
    expect(checked).toBeGreaterThanOrEqual(7);
  });
  it('uploads files the package reads as PEM, and names secrets plainly', () => {
    expect(isFileField(text('Broker CA file', 'PEM certificate(s) that sign the broker'))).toBe(true);
    expect(isFileField(text('Address', 'On the plant network'))).toBe(false);
    expect(plainLabel('User name reference')).toBe('User name');
    expect(plainLabel('Password reference')).toBe('Password');
  });
});
