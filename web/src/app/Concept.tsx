import { useMemo } from 'react';
import { useEngine, usePoll } from './engine';
import { readWords } from './words';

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
