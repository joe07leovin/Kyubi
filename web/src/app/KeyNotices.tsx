// What limits signed approvals on this box, said where writes are asked for, approved and
// signed: no inbox (a broker can only ask), broken or set-aside trust, nobody enrolled, the kill
// switch, a page that cannot sign here; and the recovery band on every screen until an admin
// acknowledges it with their key.
import type { ApprovalsView } from '../api/types';
import { Banner } from '../components/Banner';
import { en } from '../strings/en';
import { usePoll } from './engine';
import { refusalText } from './SignWithKey';
import { here, placeRefusal } from './securityKey';

const k = en.keys;

export function KeyNotices({ approvals }: { readonly approvals: ApprovalsView }) {
  const lines: string[] = [];
  if (!approvals.inbox) { lines.push(k.noInbox); }
  if (approvals.broken !== null) { lines.push(k.broken); }
  else if (!approvals.enrolled) { lines.push(k.notEnrolled); }
  else if (approvals.stopped) { lines.push(k.stopped(approvals.clears_signed, approvals.clears_needed)); }
  else if (approvals.writes_blocked) { lines.push(k.blocked); }
  if (approvals.set_aside > 0) { lines.push(k.setAside(approvals.set_aside)); }
  const refused = placeRefusal(here(), approvals.site);
  if (refused !== null) { lines.push(refusalText(refused, approvals.site)); }
  return lines.length === 0 ? null : <div role="status">{lines.map((line) => <p key={line} className="field-problem">{line}</p>)}</div>;
}

/** On every screen until an admin acknowledges it: a recovery replaced the admins. */
export function RecoveryBanner() {
  const [state] = usePoll((client, signal) => client.writes(signal), 'writes');
  const approvals = state.kind === 'ready' ? state.data.approvals : null;
  if (approvals?.recovery_open !== true) { return null; }
  return <Banner tone="fault" title={k.recoveryTitle}>
    <p>{k.recoveryText(approvals.recovered_key)}</p>
    {approvals.you_admin ? <p><a href="#/settings">{k.acknowledgeRecovery}</a></p> : null}
  </Banner>;
}
