// How many decisions wait for a person, from one source: the rail's count and the Decisions
// screen's All are this same number (the names Kyubi is not sure of plus the rule versions
// waiting for approval, plus the model versions waiting for approval, plus the relations between
// machines waiting for a person). The questions are the ones the Decisions screen asks, so both share
// the cache entries.
import { useEngine, usePoll } from './engine';
import { useLearning, waitingVersions } from './learning';

/** Only people allowed to approve writes see them counted as decisions. */
export function useWaitingWrites() {
  const [writes] = usePoll((client, signal) => client.writes(signal), 'writes');
  return writes.kind === 'ready' && writes.data.you_approve ? writes.data.waiting : undefined;
}

/** Contract changes Kyubi proposes for outputs after the model grew: never applied by
 * themselves, so each waits for a person (also shown on the output's page). */
export function useWaitingContracts() {
  const [contracts] = usePoll((client, signal) => client.outputContracts(signal), 'output-contracts');
  return contracts.kind === 'ready' ? contracts.data.outputs.filter((o) => o.proposal !== null) : undefined;
}

/** Sources whose signed inbound contract no longer reads some of their tags (a new level, a
 * renamed device): those tags wait unplaced until a person re-maps them. */
export function useBrokenSources() {
  const [sources] = usePoll((client, signal) => client.sourceContracts(signal), 'source-contracts');
  return sources.kind === 'ready' ? sources.data.sources.filter((s) => s.verdict.state === 'some_wait') : undefined;
}

export function useDecisionCount(): number | undefined {
  const { settings } = useEngine();
  const [names] = usePoll((client, signal) => client.unsure({ after: null, limit: settings.page_items }, signal), 'unsure:');
  const [rules] = usePoll((client, signal) => client.rules(signal), 'rules');
  const [learning] = useLearning();
  const writes = useWaitingWrites();
  const [vocabulary] = usePoll((client, signal) => client.kindProposals(signal), 'kind-proposals');
  const [links] = usePoll((client, signal) => client.linkProposals(signal), 'link-proposals');
  const contracts = useWaitingContracts();
  const broken = useBrokenSources();
  if (names.kind !== 'ready') {
    return undefined;
  }
  return names.data.total + (vocabulary.kind === 'ready' ? vocabulary.data.total : 0) + (rules.kind === 'ready' ? rules.data.items.filter((r) => r.waiting).length : 0) + (learning.kind === 'ready' ? waitingVersions(learning.data).length : 0) + (links.kind === 'ready' ? links.data.total : 0) + (writes?.length ?? 0) + (contracts?.length ?? 0) + (broken?.length ?? 0);
}
