// How many decisions wait for a person, from one source: the rail's count and the Decisions
// screen's All are this same number (the names Kyubi is not sure of plus the rule versions
// waiting for approval, plus the model versions waiting for approval, plus the relations between
// machines waiting for a person, plus the machine kinds Kyubi proposes). The questions are the ones the Decisions screen asks, so both share
// the cache entries.
import { useEngine, usePoll } from './engine';
import { unansweredReadings, useLearning, waitingVersions } from './learning';

/** Only people allowed to approve writes see them counted as decisions. */
export function useWaitingWrites() {
  const [writes] = usePoll((client, signal) => client.writes(signal), 'writes');
  return writes.kind === 'ready' && writes.data.you_approve ? writes.data.waiting : undefined;
}

export function useWaitingTagCount(): number | undefined {
  const [tags] = usePoll((client, signal) => client.tagPattern({ pattern: null, show: 'waiting', after: null, search: null, limit: 1 }, signal), 'waiting-tag-count');
  return tags.kind === 'ready' ? tags.data.waiting : undefined;
}

export function useDecisionCount(): number | undefined {
  const { settings } = useEngine();
  const names = useWaitingTagCount();
  const [rules] = usePoll((client, signal) => client.rules(signal), 'rules');
  const [learning] = useLearning();
  const writes = useWaitingWrites();
  const [vocabulary] = usePoll((client, signal) => client.kindProposals(signal), 'kind-proposals');
  const [links] = usePoll((client, signal) => client.linkProposals(signal), 'link-proposals');
  const [kinds] = usePoll((client, signal) => client.machineKindProposals(settings.page_items, signal), 'machine-kind-proposals');
  if (names === undefined) {
    return undefined;
  }
  return names + (vocabulary.kind === 'ready' ? vocabulary.data.total : 0) + (rules.kind === 'ready' ? rules.data.items.filter((r) => r.waiting).length : 0) + (learning.kind === 'ready' ? waitingVersions(learning.data).length + unansweredReadings(learning.data) : 0) + (links.kind === 'ready' ? links.data.total : 0) + (kinds.kind === 'ready' ? kinds.data.total : 0) + (writes?.length ?? 0);
}
