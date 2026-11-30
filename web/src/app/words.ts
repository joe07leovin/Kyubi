import type { Client } from '../api/client';
import type { WordsView } from '../api/types';

/** The whole set of words a client last read, by version: asked again only when it changed. */
const held = new WeakMap<Client, WordsView>();

/** The pages' cursor did not move on: the read stops, nothing is kept, the next poll reads again. */
export class WordsCursorStuck extends Error {}

/**
 * Every meaning's word, read in bounded pages and only when its version changed: each poll asks
 * with the version held, and an unchanged set comes back empty. Every page is of the first page's
 * version; a page of another version (the words changed while being read) starts the read again,
 * so a set is never one version's start and another's end. Only a whole set is kept.
 */
export async function readWords(client: Client, limit: number, signal: AbortSignal): Promise<WordsView> {
  const known = held.get(client);
  const first = await client.words({ after: null, limit, known: known?.version ?? null }, signal);
  if (known?.version === first.version) {
    return known;
  }
  const words = [...first.words];
  let next = first.next;
  while (next !== null) {
    const page = await client.words({ after: next, limit, known: null }, signal);
    if (page.version !== first.version) {
      return readWords(client, limit, signal);
    }
    // A cursor that does not move would ask forever: stop, and keep nothing of it.
    if (page.next !== null && page.next <= next) {
      throw new WordsCursorStuck();
    }
    words.push(...page.words);
    next = page.next;
  }
  const whole: WordsView = { language: first.language, version: first.version, words, next: null };
  held.set(client, whole);
  return whole;
}
