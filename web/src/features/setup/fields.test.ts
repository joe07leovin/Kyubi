import { describe, expect, it } from 'vitest';
import type { SetupField } from '../../api/types';
import { en } from '../../strings/en';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { asList, inWords, isFileField, isListField, listProblem, lineProblems, linesOf, plainLabel, sendable, typedLines } from './ConnectionStep';

const t = en.setup;
const list = (element: 'string' | 'object', help = 'Werte je Zeile'): SetupField => ({ id: 'x', label: 'Values', help, required: true, max_bytes: 1024, kind: { type: 'list', element, unique: true }, default: '[]', draft: null, essential: true });
const text = (label: string, help: string) => ({ id: 'x', label, help, required: false, max_bytes: 64, kind: { type: 'text' as const }, default: null, draft: null, essential: null });

describe('source form fields, by what the package says they are', () => {
  it('writes durations in words, in the largest whole unit', () => {
    expect(inWords(60_000)).toBe(t.duration(1, 'min'));
    expect(inWords(86_400_000)).toBe(t.duration(24, 'h'));
    expect(inWords(1500)).toBe(t.duration(1500, 'ms'));
    expect(inWords(0)).toBe(t.duration(0, 'ms'));
  });
  it('takes a JSON array one entry per line and says which line is wrong', () => {
    expect(isListField(list('string'))).toBe(true);
    expect(linesOf('["spBv1.0/a/#","plant/+"]')).toEqual(['spBv1.0/a/#', 'plant/+']);
    expect(lineProblems(['a', ' b', 'a', ''], true)).toEqual([t.lineProblem(2, t.lineSpaces), t.lineProblem(3, t.lineTwice), t.lineProblem(4, t.lineEmpty)]);
  });
  it('reads Windows line ends and a pasted JSON array as entries, never as a space error', () => {
    expect(typedLines('spBv1.0/CSGroup/#\r\nplant/#\r\n')).toEqual(['spBv1.0/CSGroup/#', 'plant/#']);
    expect(typedLines('["spBv1.0/CSGroup/#"]')).toEqual(['spBv1.0/CSGroup/#']);
    expect(lineProblems(typedLines('["spBv1.0/CSGroup/#"]') ?? [], true)).toEqual([]);
    expect(lineProblems(typedLines('a\r\nb') ?? [], true)).toEqual([]);
  });
  it('serializes declared string lists without trimming, dropping or coercing entries', () => {
    expect(asList('a\r\nb\r\n')).toBe('["a","b"]');
    expect(asList('["a", " b "]')).toBe('["a"," b "]');
    expect(asList('["a", {}]')).toBeNull();
    expect(asList('[1,null,true]')).toBeNull();
    expect(typedLines('["incomplete"')).toBeNull();
    expect(linesOf('[{"field":"t"}]')).toEqual(['[{"field":"t"}]']);
    const topics = { ...list('string'), id: 'topics' };
    expect(sendable([topics, { ...text('Host', ''), id: 'host' }], { topics: 'a\nb', host: 'x' })).toEqual({ topics: '["a","b"]', host: 'x' });
    expect(isListField({ ...text('Not a list', 'JSON array'), default: '[]' })).toBe(false);
    expect(isListField(list('object'))).toBe(false);
  });
  it('uses localized declarations and distinguishes empty object lists from empty string lists', () => {
    const strings = list('string', '値を入力してください');
    const objects = list('object', 'Beliebige Beschreibung');
    expect(isListField(strings)).toBe(true);
    expect(listProblem(strings, '[]')).toBeNull();
    expect(listProblem(objects, '[]')).toBeNull();
    expect(listProblem(objects, '["text"]')).toBe(t.listObjects);
    expect(listProblem(strings, '[{}]')).toBe(t.listStrings);
    expect(listProblem(strings, '["a","a"]')).not.toBeNull();
    expect(listProblem({ ...strings, kind: { type: 'list', element: 'string', unique: false } }, '["a","a"]')).toBeNull();
    const values = { x: '[{"n":9007199254740993}]' };
    expect(sendable([objects], values)).toEqual(values);
    expect(sendable([strings], { x: '[{},1]' })).toEqual({ x: '[{},1]' });
    expect(listProblem({ ...strings, max_bytes: 4 }, 'long entry')).toBe(t.listBytes(4));
  });
  it('reads list shape from every shipped declaration, never its help or example values', () => {
    const root = join(import.meta.dirname, '..', '..', '..', '..', 'connectors');
    let strings = 0;
    let objects = 0;
    for (const adapter of readdirSync(root)) {
      let file: string;
      try { file = readFileSync(join(root, adapter, 'setup.toml'), 'utf8'); } catch { continue; }
      for (const block of file.split('[[fields]]').slice(1)) {
        const kind = block.split('[fields.kind]')[1];
        if (kind === undefined || !/^type = "list"$/mu.test(kind)) { continue; }
        const element = /^element = "(string|object)"$/mu.exec(kind)?.[1];
        expect(element, adapter).toBeDefined();
        const raw = /^default = ("(?:[^"\\]|\\.)*")/mu.exec(block)?.[1];
        if (raw === undefined || (element !== 'string' && element !== 'object')) { throw new Error(adapter); }
        const shipped = String(JSON.parse(raw));
        const field: SetupField = { ...list(element), kind: { type: 'list' as const, element, unique: /^unique = true$/mu.test(kind) } };
        expect(listProblem(field, shipped), adapter).toBeNull();
        if (element === 'string') {
          expect(asList(linesOf(shipped).join('\r\n')), adapter).toBe(JSON.stringify(JSON.parse(shipped)));
          strings += 1;
        } else {
          expect(sendable([field], { x: shipped }), adapter).toEqual({ x: shipped });
          objects += 1;
        }
      }
    }
    expect(strings).toBeGreaterThan(0);
    expect(objects).toBeGreaterThan(0);
    const modbus = readFileSync(join(root, 'native-modbus-read', 'setup.toml'), 'utf8');
    expect(modbus.split('id = "groups"')[1]?.split('[[fields]]')[0]).toContain('element = "object"');
  });
  it('uploads files the package reads as PEM, and names secrets plainly', () => {
    expect(isFileField(text('Broker CA file', 'PEM certificate(s) that sign the broker'))).toBe(true);
    expect(isFileField(text('Address', 'On the plant network'))).toBe(false);
    expect(plainLabel('User name reference')).toBe('User name');
    expect(plainLabel('Password reference')).toBe('Password');
  });
});
