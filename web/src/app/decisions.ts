// How many decisions wait for a person, from one source: the rail's count and the Decisions
// screen's All are this same number (the names Kyubi is not sure of plus the rule versions
// waiting for approval). The questions are the ones the Decisions screen asks, so both share
// the cache entries.
import { useEngine, usePoll } from './engine';

export function useDecisionCount(): number | undefined {
  const { settings } = useEngine();
  const [names] = usePoll((client, signal) => client.unsure({ after: null, limit: settings.page_items }, signal), 'unsure:');
  const [rules] = usePoll((client, signal) => client.rules(signal), 'rules');
  if (names.kind !== 'ready') {
    return undefined;
  }
  return names.data.total + (rules.kind === 'ready' ? rules.data.items.filter((r) => r.waiting).length : 0);
}
