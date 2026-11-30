// Settings › Security keys: the signed approval policy as the write gateway sealed it, the
// person's own keys, registering a key (the first admin enrols with the site's recovery key),
// signing the change waiting, and the kill switch. Every step that counts is a touch of the
// person's security key; nothing here is in force before the gateway takes it.
import { useState } from 'react';
import type { ApprovalsView } from '../../api/types';
import { usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { refusedText } from '../../app/change';
import { SignStep, useSignedChange } from '../../app/SignWithKey';
import { KeyNotices } from '../../app/KeyNotices';
import { Button } from '../../components/Button';
import { DetailList } from '../../components/DetailList';
import { Panel } from '../../components/Panel';
import { TextField } from '../../components/TextField';
import { en } from '../../strings/en';

const k = en.keys;
/** The candidate a key, policy or kill-switch change names. */
const APPROVALS = 'approvals';
/** The approval policy digest a site without one names. */
const DIGEST_CHARS = 64;
const NONE = '0'.repeat(DIGEST_CHARS);

export function SecurityKeysSection({ person }: { readonly person: string | null }) {
  const [state] = usePoll((client, signal) => client.writes(signal), 'writes');
  return <Panel title={k.title}>
    <Show state={state}>{(view) => view.approvals === null ? <div className="panel-body"><p className="help">{en.writes.none}</p></div> : <Keys approvals={view.approvals} person={person} />}</Show>
  </Panel>;
}

function Keys({ approvals, person }: { readonly approvals: ApprovalsView; readonly person: string | null }) {
  const change = useSignedChange();
  const me = approvals.people.find((p) => p.name === person) ?? null;
  const seen = approvals.digest ?? NONE;
  const proposal = approvals.proposal;
  const [requests, setRequests] = useState(true);
  const [approves, setApproves] = useState<readonly string[]>(approvals.classes.map((c) => c.name));
  const [recovery, setRecovery] = useState('');
  const [checked, setChecked] = useState(false);
  const signerOfFirst = proposal?.first === true && proposal.changes.some((c) => c.change === 'add_key' && c.person === person);
  const maySign = proposal !== null && !proposal.handed && (approvals.you_admin || signerOfFirst) && !proposal.signed_by.includes(person ?? '');
  const fingerprint = proposal?.changes.find((c) => c.change === 'add_key');
  const busy = change.busy || change.toSign !== null;
  return <div className="panel-body">
    <DetailList rows={[
      { label: k.site, value: approvals.site ?? k.noSite },
      { label: k.yours, value: me === null || me.keys.length === 0 ? k.none : me.keys.map((key) => k.fingerprint(key.fingerprint)).join(' · ') },
    ]} />
    <p className="help">{approvals.enrolled ? k.version(approvals.version) : k.notEnrolled}</p>
    <KeyNotices approvals={approvals} />
    {change.said === null || change.said.kind === 'done' ? null : <p className="field-problem" role="alert">{change.said.kind === 'refused' ? refusedText(change.said) : en.unreachable.title}</p>}
    {change.toSign === null ? null : <SignStep key={change.toSign.review.digest} signing={change.toSign.signing} onAnswer={change.answer} onCancel={change.cancel} />}
    {proposal === null ? (
      <form aria-label={approvals.enrolled ? k.register : k.registerFirst} onSubmit={(e) => {
        e.preventDefault();
        change.start(seen, APPROVALS, { change: 'register_key', requests, approves, ...(approvals.enrolled ? {} : { recovery }) });
      }}>
        <h4 className="caption">{approvals.enrolled ? k.register : k.registerFirst}</h4>
        <label className="check"><input type="checkbox" checked={requests} disabled={busy} onChange={(e) => { setRequests(e.target.checked); }} />{k.requests}</label>
        {approvals.classes.map((c) => (
          <label key={c.name} className="check"><input type="checkbox" checked={approves.includes(c.name)} disabled={busy} onChange={(e) => {
            setApproves(e.target.checked ? [...approves, c.name] : approves.filter((a) => a !== c.name));
          }} />{k.approves(c.name)}</label>
        ))}
        {approvals.enrolled ? null : <TextField id="keys-recovery" label={k.recovery} value={recovery} onChange={setRecovery} type="password" technical required disabled={busy} />}
        <p className="help">{approvals.enrolled ? k.registerMeans : `${k.firstMeans} ${k.recoveryMeans}`}</p>
        <Button type="submit" className="btn-2" busy={busy} disabled={!approvals.enrolled && recovery.trim() === ''}>{approvals.enrolled ? k.register : k.registerFirst}</Button>
      </form>
    ) : (
      <section aria-labelledby="keys-waiting">
        <h4 id="keys-waiting" className="caption">{proposal.first ? k.firstWaiting : k.waiting}</h4>
        <ul className="plain">
          {proposal.changes.map((c) => <li key={`${c.change}:${c.person}`}>{c.change === 'add_key' ? k.addKey(c.person, c.fingerprint) : k.roles(c.person, c.admin, c.requests, c.approves)}</li>)}
        </ul>
        <p className="help">{proposal.handed ? k.handed : k.signedBy(proposal.signed_by, proposal.needed)}</p>
        {maySign ? <>
          {proposal.first && fingerprint !== undefined ? (
            <label className="check"><input type="checkbox" checked={checked} disabled={busy} onChange={(e) => { setChecked(e.target.checked); }} />{k.checkFingerprint}</label>
          ) : null}
          <div className="acts">
            <button type="button" className="btn-2" disabled={busy} onClick={() => { change.start(proposal.digest, APPROVALS, { change: 'discard_policy' }); }}>{k.discard}</button>
            <Button type="button" className="btn-2" busy={busy} disabled={proposal.first && !checked} onClick={() => { change.start(proposal.digest, APPROVALS, { change: 'sign_policy' }); }}>{k.signChange}</Button>
          </div>
        </> : proposal.handed ? null : <p className="help">{k.adminOnly}</p>}
      </section>
    )}
    {approvals.enrolled ? <section aria-labelledby="keys-kill">
      <h4 id="keys-kill" className="caption">{k.clear}</h4>
      <p className="help">{approvals.stopped ? k.stopped(approvals.clears_signed, approvals.clears_needed) : k.running}</p>
      {approvals.stopped && approvals.you_admin ? <>
        <p className="help">{k.clearMeans}</p>
        <div className="acts"><Button type="button" className="btn-2" busy={busy} onClick={() => { change.start(seen, APPROVALS, { change: 'clear_kill' }); }}>{k.clear}</Button></div>
      </> : null}
      {approvals.recovery_open && approvals.you_admin ? (
        <div className="acts"><Button type="button" className="btn-2" busy={busy} onClick={() => { change.start(seen, APPROVALS, { change: 'acknowledge_recovery' }); }}>{k.acknowledgeRecovery}</Button></div>
      ) : null}
    </section> : null}
  </div>;
}
