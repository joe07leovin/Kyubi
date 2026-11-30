// Site › Writes (v27 site-writes.html): what may be written within which limits, what waits for
// approval, and the last writes with how each ended. A requester asks for a value on a point; an
// approver approves or refuses a waiting request. The page only hands the command to the write
// gateway, which checks every limit again, writes once, reads back and seals the outcome.
import { Button } from '../../components/Button';
import { useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { operation, type Outcome, refusedText } from '../../app/change';
import { SignStep, useSignedChange } from '../../app/SignWithKey';
import { KeyNotices } from '../../app/KeyNotices';
import { useEngine, usePoll } from '../../app/engine';
import { writeReceiptHref as receiptHref } from '../../app/site';
import { Show } from '../../app/Polled';
import type { WritablePoint, WriteChange, WriteOutcome, WritesView } from '../../api/types';
import { DetailList } from '../../components/DetailList';
import { EmptyState } from '../../components/EmptyState';
import { StatusBadge, type Tone } from '../../components/StatusBadge';
import { Truncate } from '../../components/Truncate';
import { Select } from '../../components/Select';
import { TextField } from '../../components/TextField';
import { en } from '../../strings/en';
import { queryKeys } from '../../api/queryKeys';
import { within } from '../../lib/timers';
import { useUrlState } from '../../app/url';
import type { WriteReceiptStep } from '../../api/types';

const w = en.writes;

const TONES: Readonly<Record<WriteOutcome, Tone>> = { rejected: 'none', sent: 'ok', refused: 'fault', not_sent: 'warn', uncertain: 'warn', confirmed: 'ok', manual_check: 'fault', approved: 'none', cancelled: 'none', reached: 'ok', not_reached: 'fault', created: 'ok' };

/** `bannered`: a fault banner shows above, and its action is the page's one primary. */
export function Writes({ bannered = false }: { readonly bannered?: boolean }) {
  const [state] = usePoll((client, signal) => client.writes(signal), 'writes');
  return <Show state={state}>{(view) => <WritesBody view={view} bannered={bannered} />}</Show>;
}

interface Decide {
  readonly busy: boolean;
  readonly said: Outcome | null;
  readonly receipt: string | null;
  readonly unresolved: string | null;
  readonly checked: boolean;
  readonly reconcile: () => void;
  readonly run: (policy: string, id: string, change: WriteChange) => void;
  /** The reviewed change waiting for the person's key, and its ceremony. */
  readonly signed: ReturnType<typeof useSignedChange>;
}

/** One write change: reviewed on the policy the person saw, signed with the person's security
 * key over exactly what the screen shows, applied, then the writes reload. */
function useWriteChange(): Decide {
  const { client, settings } = useEngine();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [receipt, setReceipt] = useState<string | null>(null);
  const [pending, setPending] = useState<{ readonly id: string; readonly change: WriteChange['change'] } | null>(null);
  const [checked, setChecked] = useState(false);
  const asked = useRef<{ readonly id: string | null; readonly change: WriteChange['change'] } | null>(null);
  const signed = useSignedChange((outcome) => {
    const command = asked.current;
    if (outcome.kind === 'done') {
      setReceipt(command?.id ?? null);
    } else if (command?.id != null && (outcome.kind === 'unreachable' || ['timeout', 'unavailable', 'audit_unavailable', 'not_found'].includes(outcome.code))) {
      setPending({ id: command.id, change: command.change });
    }
  });
  const [said, setSaid] = useState<Outcome | null>(null);
  return {
    busy: busy || signed.busy || signed.toSign !== null,
    said: said ?? signed.said,
    receipt,
    unresolved: pending?.id ?? null,
    checked,
    signed,
    reconcile: () => {
      if (pending === null || busy) { return; }
      setBusy(true);
      setChecked(false);
      void operation(async () => {
        const view = await within(settings.change_wait_ms, (signal) => client.writes(signal));
        const waiting = pending.change === 'request' && view.waiting.some((write) => write.id === pending.id);
        const latest = view.last.find((write) => write.id === pending.id);
        if (!waiting && latest === undefined) { return { kind: 'unreachable' }; }
        setReceipt(pending.id);
        setPending(null);
        return { kind: 'done' };
      }).then(async (outcome) => {
        setChecked(true);
        setSaid(outcome);
        setBusy(false);
        await cache.invalidateQueries({ queryKey: queryKeys.view('writes') });
      });
    },
    run: (policy, id, c) => {
      if (busy || signed.busy || signed.toSign !== null || pending !== null) { return; }
      setSaid(null);
      setReceipt(null);
      setChecked(false);
      asked.current = { id: null, change: c.change };
      signed.start(policy, id, c, (review) => { asked.current = { id: review.command_id ?? review.digest, change: c.change }; });
    },
  };
}

function WritesBody({ view, bannered }: { readonly view: WritesView; readonly bannered: boolean }) {
  const decide = useWriteChange();
  const [write, setWrite] = useUrlState('write');
  const [dismissed, setDismissed] = useState<string | null>(null);
  const shown = write !== '' ? write : decide.receipt !== dismissed ? decide.receipt : null;
  const closeReceipt = () => { setDismissed(decide.receipt); setWrite(''); };
  if (view.points.length === 0 && view.waiting.length === 0 && view.last.length === 0) {
    return shown === null ? <EmptyState text={w.none} /> : <Receipt id={shown} view={view} close={closeReceipt} acknowledged={shown === decide.receipt} />;
  }
  const ttl = Math.max(0, ...view.points.map((p) => p.ttl_ms));
  const policy = view.policy;
  const approves = view.you_approve && policy !== null;
  const asking: WritesView = { ...view, points: view.points.filter((p) => !p.business) };
  // A held point is a fault: its release is the page's one primary action.
  const releasing = view.holds.some((h) => h.you_release);
  // A commissioning is signed on the approval policy in force.
  const trustDigest = view.approvals?.digest ?? null;
  return <>
    <p className="writes-policy">
      <span>{w.policy(view.points.length)}</span>
      <span>{view.approvers > 0 ? w.approval : w.noApprover}</span>
      {ttl > 0 ? <span>{w.expire(ttl)}</span> : null}
      <span>{w.sealed}</span>
    </p>
    {decide.unresolved === null ? (
      decide.said === null ? null : <p className={decide.said.kind === 'done' ? 'state state-ok' : 'field-problem'} role="status">
        {decide.said.kind === 'done' ? w.handed : decide.said.kind === 'refused' ? refusedText(decide.said) : en.unreachable.title}
        {decide.receipt === null ? null : <> <a href={receiptHref(decide.receipt)}>{w.requestId(decide.receipt)}</a></>}
      </p>
    ) : <div>
      <p className="field-problem" role="status">{decide.checked ? w.stillUnknown(decide.unresolved) : w.unknown(decide.unresolved)}</p>
      <Button type="button" className="btn-2" busy={decide.busy} onClick={decide.reconcile}>{w.reconcile}</Button>
    </div>}
    {view.approvals === null ? null : <KeyNotices approvals={view.approvals} />}
    {decide.signed.toSign === null ? null : <SignStep key={decide.signed.toSign.review.digest} signing={decide.signed.toSign.signing} onAnswer={decide.signed.answer} onCancel={decide.signed.cancel} />}
    {shown === null ? null : <Receipt id={shown} view={view} close={closeReceipt} acknowledged={shown === decide.receipt} />}
    {view.holds.length === 0 ? null : <Holds view={view} decide={decide} bannered={bannered} />}
    <div className="cols3">
      <section aria-labelledby="writes-points">
        <h3 id="writes-points" className="caption">{w.points}</h3>
        <DetailList rows={view.points.map((p) => ({ label: p.alias, value: <span><Truncate text={`${p.source} ${p.address}`} mono /><span className="help writes-limits">{p.business ? w.business : w.limits(p.minimum, p.maximum, p.max_step)}</span>{p.owner === null ? null : <span className="help writes-limits">{w.owner(p.owner)}</span>}{p.deadband === null ? null : <span className="help writes-limits">{w.deadband(p.deadband, p.unit)}</span>}{p.fence === null ? null : <span className="help writes-limits">{p.fence.proven ? w.fenceProven(p.fence.by, en.shortWhen(p.fence.at_ms)) : w.fenceNotProven(p.fence.words)}</span>}{p.you_commission && trustDigest !== null ? <span className="acts"><button type="button" className="btn-2" disabled={decide.busy || decide.unresolved !== null} onClick={() => { decide.run(trustDigest, 'approvals', { change: 'commission', point: p.alias }); }}>{w.commission}</button></span> : null}</span> }))} />
        {/* A business point is asked for by a rule or a requester's system, with its fields. */}
        {view.you_request && policy !== null && asking.points.length > 0 ? <Ask view={asking} policy={policy} decide={decide} /> : null}
      </section>
      <section aria-labelledby="writes-waiting">
        <h3 id="writes-waiting" className="caption">{w.waiting}</h3>
        {view.waiting.length === 0 ? <p className="help">{w.noneWaiting}</p> : (
          <ul className="plain writes-list">
            {view.waiting.map((r, i) => (
              <li key={r.id}>
                <a className="mono" href={receiptHref(r.id)}>{w.requestId(r.id)}</a>
                <strong><Truncate text={r.fields.length > 0 ? w.create(r.source, r.address) : w.set(`${r.source} ${r.address}`, r.value)} /></strong>
                {r.fields.length > 0 ? <Truncate text={w.fields(r.fields)} mono /> : null}
                <span className="help">{w.asked(r.by, en.shortWhen(r.at_ms), en.shortWhen(r.expires_ms))}</span>
                <Truncate text={w.because(r.reason)} />
                {approves ? (
                  <span className="acts">
                    <button type="button" className="btn-2" disabled={decide.busy || decide.unresolved !== null} onClick={() => { decide.run(policy, r.id, { change: 'refuse', id: r.id }); }}>{w.refuse}</button>
                    {/* One primary action on the page: the oldest request's, unless a fault's. */}
                    <button type="button" className={i === 0 && !bannered && !releasing ? 'btn' : 'btn-2'} data-primary={i === 0 && !bannered && !releasing ? true : undefined} disabled={decide.busy || decide.unresolved !== null} onClick={() => { decide.run(policy, r.id, { change: 'approve', id: r.id }); }}>{w.approve}</button>
                  </span>
                ) : null}
              </li>
            ))}
          </ul>
        )}
        {view.not_kept > 0 ? <p className="help">{w.notKept(view.not_kept)}</p> : null}
        <p className="help">{approves ? w.approveMeans : view.you_approve ? w.gatewayNotRunning : w.approveWhere}</p>
      </section>
      <section aria-labelledby="writes-last">
        <h3 id="writes-last" className="caption">{w.last}</h3>
        {view.last.length === 0 ? <p className="help">{w.noneYet}</p> : (
          <ul className="plain writes-list">
            {view.last.map((l) => (
              <li key={`${l.id}:${String(l.at_ms)}:${l.outcome}`}>
                <a className="mono" href={receiptHref(l.id)}>{w.requestId(l.id)}</a>
                <span className="figure">{en.shortWhen(l.at_ms)}</span>
                <Truncate text={w.write(l.source, l.address, l.value)} mono />
                <StatusBadge tone={TONES[l.outcome]} label={w.outcomes[l.outcome]} />
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  </>;
}

/** Points another writer moved while Kyubi owns them: both values, when and where the other
 * value was read, and the release an approver signs with their key. */
function Holds({ view, decide, bannered }: { readonly view: WritesView; readonly decide: Decide; readonly bannered: boolean }) {
  const { now } = useEngine();
  const digest = view.approvals?.digest ?? null;
  const value = (n: number | null, unit: string | null) => (n === null ? en.keys.notWritten : en.keys.valueWith(n, unit));
  return <section className="panel" aria-labelledby="writes-held">
    <div className="panel-head"><h3 id="writes-held" className="h3">{w.held}</h3></div>
    <div className="panel-body">
      <p className="help">{w.heldMeans}</p>
      <ul className="plain writes-list">
        {view.holds.map((h, i) => (
          <li key={h.hold}>
            <strong>{h.point}</strong>
            <StatusBadge tone="fault" label={w.heldSince(en.when(h.held_at_ms, now()))} />
            <DetailList rows={[
              { label: en.keys.kyubiValue, value: <span className="figure">{value(h.kyubi, h.unit)}</span> },
              { label: en.keys.otherValue, value: <span className="figure">{value(h.other, h.unit)}</span> },
              { label: en.keys.seenAt, value: en.when(h.seen_at_ms, now()) },
              { label: w.seenWhere, value: <span className="mono">{h.source}</span> },
            ]} />
            <span className="help">{w.releasedBy(h.released_by, h.releases_needed)}</span>
            {h.you_release && digest !== null ? (
              <span className="acts">
                <button type="button" className={i === 0 && !bannered ? 'btn' : 'btn-2'} data-primary={i === 0 && !bannered ? true : undefined} disabled={decide.busy || decide.unresolved !== null} onClick={() => { decide.run(digest, 'approvals', { change: 'release', point: h.point, hold: h.hold }); }}>{w.release}</button>
              </span>
            ) : <span className="help">{w.releaseWho}</span>}
          </li>
        ))}
      </ul>
    </div>
  </section>;
}

function Receipt({ id, view, close, acknowledged }: { readonly id: string; readonly view: WritesView; readonly close: () => void; readonly acknowledged: boolean }) {
  const { now } = useEngine();
  const when = (at: number) => en.when(at, now());
  const separator = ' · ';
  const waiting = view.waiting.find((item) => item.id === id);
  const latest = view.last.find((item) => item.id === id);
  const evidence = latest?.receipt;
  const target = waiting ?? latest;
  const expires = waiting?.expires_ms ?? evidence?.expires_ms;
  const step = (entry: WriteReceiptStep | null | undefined) => entry == null ? null : (
    <span>{when(entry.at_ms)}{entry.actor === null ? null : `${separator}${entry.actor}`}{entry.value === null ? null : <>{separator}<span className="figure">{entry.value}</span></>}{separator}<span className="mono">{entry.evidence}</span></span>
  );
  return <section className="panel" aria-labelledby="write-receipt-title">
    <div className="panel-head">
      <h3 id="write-receipt-title" className="h3">{w.requestId(id)}</h3>
      <Button type="button" className="btn-2" onClick={close}>{w.closeReceipt}</Button>
    </div>
    <div className="panel-body">
      {target === undefined ? <p role="status">{acknowledged ? w.receiptRefreshing : w.stillUnknown(id)}</p> : <DetailList rows={[
        { label: w.receiptTarget, value: <Truncate text={w.write(target.source, target.address, target.value)} /> },
        { label: w.requested, value: step(evidence?.requested) ?? (waiting === undefined ? null : `${when(waiting.at_ms)}${separator}${waiting.by}`) },
        { label: w.receiptExpiry, value: expires == null ? null : when(expires) },
        { label: w.approved, value: step(evidence?.approved) },
        { label: w.attempted, value: step(evidence?.attempted) },
        { label: w.before, value: step(evidence?.before) },
        { label: w.readback, value: step(evidence?.readback) },
        { label: w.receiptOutcome, value: latest === undefined ? w.waiting : <>{w.outcomes[latest.outcome]}{separator}{when(latest.at_ms)}{evidence == null ? null : <>{separator}<span className="mono">{evidence.evidence}</span></>}</> },
      ]} />}
    </div>
  </section>;
}

/** Ask for a value on one point: the gateway checks the limits when it is approved. */
function Ask({ view, policy, decide }: { readonly view: WritesView; readonly policy: string; readonly decide: Decide }) {
  const [alias, setAlias] = useState(view.points[0]?.alias ?? '');
  const [value, setValue] = useState('');
  const [reason, setReason] = useState('');
  const [replace, setReplace] = useState(false);
  const point: WritablePoint | undefined = view.points.find((p) => p.alias === alias);
  if (point === undefined) {
    return null;
  }
  const waiting = view.waiting.some((r) => r.source === point.source && r.address === point.address);
  const number = value.trim() === '' ? Number.NaN : Number(value);
  // Whether the number fits the point's datatype (a whole number, a float) is the gateway's check.
  const problem = value.trim() === '' ? null : !Number.isFinite(number) ? w.aNumber : number < point.minimum || number > point.maximum ? w.outside(point.minimum, point.maximum) : null;
  const ready = Number.isFinite(number) && problem === null && reason.trim() !== '' && (!waiting || replace);
  return (
    <form className="writes-ask" aria-label={w.ask} onSubmit={(e) => {
      e.preventDefault();
      if (ready && !decide.busy && decide.unresolved === null) {
        decide.run(policy, point.alias, { change: 'request', point: point.alias, value: number, reason: reason.trim(), replace });
      }
    }}>
      <h4 className="caption">{w.ask}</h4>
      {view.points.length > 1 ? (
        <div className="field">
          <label htmlFor="writes-point">{w.point}</label>
          <Select id="writes-point" value={alias} disabled={decide.busy} onChange={(e) => { setAlias(e.target.value); setReplace(false); }}>
            {view.points.map((p) => <option key={p.alias} value={p.alias}>{p.alias}</option>)}
          </Select>
        </div>
      ) : null}
      <TextField id="writes-value" label={w.value(point.alias)} value={value} onChange={setValue} error={problem} disabled={decide.busy} required />
      <TextField id="writes-reason" label={w.reason} value={reason} onChange={setReason} disabled={decide.busy} required />
      {waiting ? (
        <label className="check">
          <input type="checkbox" checked={replace} disabled={decide.busy} onChange={(e) => { setReplace(e.target.checked); }} />
          {w.replace}
        </label>
      ) : null}
      <p className="help">{waiting && !replace ? w.busy : w.askMeans}</p>
      <Button type="submit" className="btn-2" disabled={!ready || decide.unresolved !== null} busy={decide.busy}>{w.send}</Button>
    </form>
  );
}
