import { useMemo } from 'react';
import { useEngine, usePoll } from './engine';
import type { Client } from '../api/client';
import type { WordsView } from '../api/types';

/** The whole set of words a client last read, by version: asked again only when it changed. */
const held = new WeakMap<Client, WordsView>();

/**
 * Every meaning's word, read in bounded pages and only when its version changed: each poll asks
 * with the version held, and an unchanged set comes back empty.
 */
async function readWords(client: Client, limit: number, signal: AbortSignal): Promise<WordsView> {
  const known = held.get(client);
  const first = await client.words({ after: null, limit, known: known?.version ?? null }, signal);
  if (known?.version === first.version) {
    return known;
  }
  const words = [...first.words];
  let next = first.next;
  while (next !== null) {
    const page = await client.words({ after: next, limit, known: null }, signal);
    // A cursor that does not move would ask forever: stop; the next poll reads it again.
    if (page.next !== null && page.next <= next) {
      break;
    }
    words.push(...page.words);
    next = page.next;
  }
  const whole: WordsView = { language: first.language, version: first.version, words, next: null };
  held.set(client, whole);
  return whole;
}

/**
 * Labels for meanings, from the one words read (docs/designs/thesaurus.md): the site's accepted
 * word, else the dictionary's, held by number. A view may name a meaning by its number, `#n`, or
 * its frozen key; a person never reads the key, except while the words load or for a meaning the
 * dictionary does not hold (or a key two kinds share, which cannot say which).
 */
export function useConceptLabels(): (meaning: string | number) => string {
  const { settings } = useEngine();
  const [words] = usePoll((client, signal) => readWords(client, settings.page_items, signal), 'concept-words');
  return useMemo(() => {
    const ready = words.kind === 'ready' ? words.data.words : [];
    const byNumber = new Map(ready.map((w) => [w.id, w.label] as const));
    const numbersOfKey = new Map<string, number[]>();
    for (const w of ready) {
      numbersOfKey.set(w.key, [...(numbersOfKey.get(w.key) ?? []), w.id]);
    }
    const numberOf = (meaning: string | number): number | undefined => {
      if (typeof meaning === 'number') { return meaning; }
      const written = /^#(\d+)$/u.exec(meaning);
      if (written?.[1] !== undefined) { return Number(written[1]); }
      const numbers = numbersOfKey.get(meaning);
      return numbers?.length === 1 ? numbers[0] : undefined;
    };
    return (meaning: string | number) => {
      const id = numberOf(meaning);
      return (id === undefined ? undefined : byNumber.get(id)) ?? String(meaning);
    };
  }, [words]);
}

/** A meaning as a person reads it. */
export function Concept({ value }: { readonly value: string | number }) {
  const label = useConceptLabels();
  return <>{label(value)}</>;
}
