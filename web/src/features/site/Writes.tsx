// Site › Writes (v27 site-writes.html): what may be written within which limits, what waits for
// approval, and the last writes with how each ended. A requester asks for a value on a point; an
// approver approves or refuses a waiting request. The page only hands the command to the write
// gateway, which checks every limit again, writes once, reads back and seals the outcome.
import { Button } from '../../components/Button';
import { useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useEngineChange, type Outcome } from '../../app/change';
import { useAttention } from '../../app/Faults';
import { useEngine, usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import type { WritablePoint, WriteChange, WriteOutcome, WritesView } from '../../api/types';
import { DetailList } from '../../components/DetailList';
import { EmptyState } from '../../components/EmptyState';
import { StatusBadge, type Tone } from '../../components/StatusBadge';
import { TextField } from '../../components/TextField';
import { en } from '../../strings/en';
import { queryKeys } from '../../api/queryKeys';

const w = en.writes;

const TONES: Readonly<Record<WriteOutcome, Tone>> = { rejected: 'none', sent: 'ok', refused: 'fault', not_sent: 'warn', uncertain: 'warn', confirmed: 'ok', manual_check: 'fault', approved: 'none', cancelled: 'none', reached: 'ok', not_reached: 'fault', created: 'ok' };

export function Writes() {
  const [state] = usePoll((client, signal) => client.writes(signal), 'writes');
  return <Show state={state}>{(view) => <WritesBody view={view} />}</Show>;
}

interface Decide {
  readonly busy: boolean;
  readonly said: Outcome | null;
  readonly run: (policy: string, id: string, change: WriteChange) => void;
}

/** One write change: reviewed on the policy the person saw, applied, then the writes reload. */
function useWriteChange(): Decide {
  const { client } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Outcome | null>(null);
  return {
    busy,
    said,
    run: (policy, id, c) => {
      setBusy(true);
      setSaid(null);
      void engineChange(() => client.reviewWrite(policy, id, c).then((review) => client.applyWrite(review))).then(async (outcome) => {
        await cache.invalidateQueries({ queryKey: queryKeys.engine });
        setBusy(false);
        setSaid(outcome);
      });
    },
  };
}

function WritesBody({ view }: { readonly view: WritesView }) {
  const decide = useWriteChange();
  // One primary action per screen: a fault's own action comes first while its banner shows.
  const attention = useAttention();
  if (view.points.length === 0 && view.waiting.length === 0 && view.last.length === 0) {
    return <EmptyState text={w.none} />;
  }
  const ttl = Math.max(0, ...view.points.map((p) => p.ttl_ms));
  const policy = view.policy;
  const approves = view.you_approve && policy !== null;
  const asking: WritesView = { ...view, points: view.points.filter((p) => !p.business) };
  return <>
    <p className="writes-policy">
      <span>{w.policy(view.points.length)}</span>
      <span>{view.approvers > 0 ? w.approval : w.noApprover}</span>
      {ttl > 0 ? <span>{w.expire(ttl)}</span> : null}
      <span>{w.sealed}</span>
    </p>
    {decide.said === null ? null : <p className={decide.said.kind === 'done' ? 'state state-ok' : 'field-problem'} role="status">{decide.said.kind === 'done' ? w.handed : decide.said.kind === 'refused' ? en.refused[decide.said.code] : en.unreachable.title}</p>}
    <div className="cols3">
      <section aria-labelledby="writes-points">
        <h3 id="writes-points" className="caption">{w.points}</h3>
        <DetailList rows={view.points.map((p) => ({ label: p.alias, value: <span><span className="mono">{p.source} {p.address}</span><span className="help writes-limits">{p.business ? w.business : w.limits(p.minimum, p.maximum, p.max_step)}</span></span> }))} />
        {/* A business point is asked for by a rule or a requester's system, with its fields. */}
        {view.you_request && policy !== null && asking.points.length > 0 ? <Ask view={asking} policy={policy} decide={decide} /> : null}
      </section>
      <section aria-labelledby="writes-waiting">
        <h3 id="writes-waiting" className="caption">{w.waiting}</h3>
        {view.waiting.length === 0 ? <p className="help">{w.noneWaiting}</p> : (
          <ul className="plain writes-list">
            {view.waiting.map((r, i) => (
              <li key={r.id}>
                <strong>{r.fields.length > 0 ? w.create(r.source, r.address) : w.set(`${r.source} ${r.address}`, r.value)}</strong>
                {r.fields.length > 0 ? <span className="mono">{w.fields(r.fields)}</span> : null}
                <span className="help">{w.asked(r.by, en.shortWhen(r.at_ms), en.shortWhen(r.expires_ms))}</span>
                <span>{w.because(r.reason)}</span>
                {approves ? (
                  <span className="acts">
                    <button type="button" className="btn-2" disabled={decide.busy} onClick={() => { decide.run(policy, r.id, { change: 'refuse', id: r.id }); }}>{w.refuse}</button>
                    {/* One primary action on the page: the oldest request's, unless a fault's. */}
                    <button type="button" className={i === 0 && !attention.visible ? 'btn' : 'btn-2'} data-primary={i === 0 && !attention.visible ? true : undefined} disabled={decide.busy} onClick={() => { decide.run(policy, r.id, { change: 'approve', id: r.id }); }}>{w.approve}</button>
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
                <span className="figure">{en.shortWhen(l.at_ms)}</span>
                <span className="mono">{w.write(l.source, l.address, l.value)}</span>
                <StatusBadge tone={TONES[l.outcome]} label={w.outcomes[l.outcome]} />
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  </>;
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
      if (ready) {
        decide.run(policy, point.alias, { change: 'request', point: point.alias, value: number, reason: reason.trim(), replace });
        setValue('');
        setReason('');
        setReplace(false);
      }
    }}>
      <h4 className="caption">{w.ask}</h4>
      {view.points.length > 1 ? (
        <div className="field">
          <label htmlFor="writes-point">{w.point}</label>
          <select id="writes-point" className="select" value={alias} onChange={(e) => { setAlias(e.target.value); setReplace(false); }}>
            {view.points.map((p) => <option key={p.alias} value={p.alias}>{p.alias}</option>)}
          </select>
        </div>
      ) : null}
      <TextField id="writes-value" label={w.value(point.alias)} value={value} onChange={setValue} error={problem} required />
      <TextField id="writes-reason" label={w.reason} value={reason} onChange={setReason} required />
      {waiting ? (
        <label className="check">
          <input type="checkbox" checked={replace} onChange={(e) => { setReplace(e.target.checked); }} />
          {w.replace}
        </label>
      ) : null}
      <p className="help">{waiting && !replace ? w.busy : w.askMeans}</p>
      <Button type="submit" className="btn-2" disabled={!ready} busy={decide.busy}>{w.send}</Button>
    </form>
  );
}
