import { useEngine, usePoll } from './engine';
import { refusedText, type Outcome } from './change';
import { en } from '../strings/en';

const t = en.confirmationEvidence;

/** Show the site's own pack labels, including a distinct state when the read fails. */
export function AcceptedEvidence() {
  const { settings } = useEngine();
  const [view] = usePoll((client, signal) => client.unsure({ after: null, limit: settings.page_items }, signal), 'unsure:');
  if (view.kind !== 'ready') { return <>{view.kind === 'loading' ? t.pending : t.unavailable}</>; }
  return <>{view.data.evidence.length === 0 ? t.empty : t.accepted(view.data.evidence.map((kind) => kind.label))}</>;
}

export function MappingRefusal({ outcome }: { readonly outcome: Extract<Outcome, { kind: 'refused' }> }) {
  if (outcome.reason !== 'evidence_unknown') { return <>{refusedText(outcome)}</>; }
  return <><AcceptedEvidence /> {t.add} <a href="#/settings?section=confirmation-evidence">{t.settings}</a></>;
}
