import { useMemo } from 'react';
import { usePoll } from '../app/engine';

/**
 * Labels for meanings, from the one words read (docs/designs/thesaurus.md): the site's accepted
 * word, else the dictionary's. Views carry a meaning's frozen key; a person never reads it,
 * except while the words load or for a key the dictionary does not hold.
 */
export function useConceptLabels(): (key: string) => string {
  const [words] = usePoll((client, signal) => client.words(signal), 'words');
  return useMemo(() => {
    const labels = new Map(words.kind === 'ready' ? words.data.words.map((w) => [w.key, w.label] as const) : []);
    return (key: string) => labels.get(key) ?? key;
  }, [words]);
}

/** A meaning as a person reads it. */
export function Concept({ value }: { readonly value: string }) {
  const label = useConceptLabels();
  return <>{label(value)}</>;
}
