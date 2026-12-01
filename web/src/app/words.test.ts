import { describe, expect, it } from 'vitest';
import { Client } from '../api/client';
import { fakeEngine } from '../test/fakeEngine';
import { readWords, WordsCursorStuck } from './words';

const word = (id: number, label: string) => ({ id, group: 'equipment_class', key: `k${String(id)}`, label });
const page = (version: string, words: ReturnType<typeof word>[], next: number | null) => ({
  status: 200,
  body: { language: 'de', version, words, next },
});

describe('readWords', () => {
  it('starts again when a page is of another version, and keeps only one version whole', async () => {
    // The words change between the first page and the second: v1's start, then v2 throughout.
    let version = 'v1';
    const fake = fakeEngine({
      'look:words': (body) => {
        const after = body.after;
        const reply = after === null
          ? page(version, [word(1, `${version}-a`)], 1)
          : page(version, [word(2, `${version}-b`)], null);
        version = 'v2';
        return reply;
      },
    });
    const words = await readWords(new Client('t', fake.fetcher), 1, new AbortController().signal);
    expect(words.version).toBe('v2');
    expect(words.words.map((w) => w.label)).toEqual(['v2-a', 'v2-b']);
  });

  it('a cursor that does not move keeps nothing: the next read asks for the whole set again', async () => {
    let stuck = true;
    const fake = fakeEngine({
      'look:words': (body) => body.after === null
        ? page('v1', [word(1, 'a')], 1)
        : page('v1', [word(2, 'b')], stuck ? 1 : null),
    });
    const client = new Client('t', fake.fetcher);
    await expect(readWords(client, 1, new AbortController().signal)).rejects.toBeInstanceOf(WordsCursorStuck);
    stuck = false;
    const before = fake.calls.length;
    const words = await readWords(client, 1, new AbortController().signal);
    expect(fake.calls[before]?.body.known).toBeNull();
    expect(words.words.map((w) => w.label)).toEqual(['a', 'b']);
  });
});
