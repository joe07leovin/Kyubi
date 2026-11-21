// Site › Writes (v27 site-writes.html): what may be written within which limits, what waits for
// approval, and the last writes with how each ended. Read only: approving happens through the
// write gateway, never from this page.
import { usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import type { WriteOutcome, WritesView } from '../../api/types';
import { DetailList } from '../../components/DetailList';
import { EmptyState } from '../../components/EmptyState';
import { StatusBadge, type Tone } from '../../components/StatusBadge';
import { en } from '../../strings/en';

const w = en.writes;

const TONES: Readonly<Record<WriteOutcome, Tone>> = { rejected: 'none', sent: 'ok', refused: 'fault', not_sent: 'warn', uncertain: 'warn', confirmed: 'ok', manual_check: 'fault' };

export function Writes() {
  const [state] = usePoll((client, signal) => client.writes(signal), 'writes');
  return <Show state={state}>{(view) => <WritesBody view={view} />}</Show>;
}

function WritesBody({ view }: { readonly view: WritesView }) {
  if (view.points.length === 0 && view.waiting.length === 0 && view.last.length === 0) {
    return <EmptyState text={w.none} />;
  }
  const ttl = Math.max(0, ...view.points.map((p) => p.ttl_ms));
  return <>
    <p className="writes-policy">
      <span>{w.policy(view.points.length)}</span>
      <span>{view.approvers > 0 ? w.approval : w.noApprover}</span>
      {ttl > 0 ? <span>{w.expire(ttl)}</span> : null}
      <span>{w.sealed}</span>
    </p>
    <div className="cols3">
      <section aria-labelledby="writes-points">
        <h3 id="writes-points" className="caption">{w.points}</h3>
        <DetailList rows={view.points.map((p) => ({ label: p.alias, value: <span><span className="mono">{p.source} {p.address}</span><span className="help writes-limits">{w.limits(p.minimum, p.maximum, p.max_step)}</span></span> }))} />
      </section>
      <section aria-labelledby="writes-waiting">
        <h3 id="writes-waiting" className="caption">{w.waiting}</h3>
        {view.waiting.length === 0 ? <p className="help">{w.noneWaiting}</p> : (
          <ul className="plain writes-list">
            {view.waiting.map((r) => (
              <li key={r.id}>
                <strong>{w.set(`${r.source} ${r.address}`, r.value)}</strong>
                <span className="help">{w.asked(r.by, en.shortWhen(r.at_ms), en.shortWhen(r.expires_ms))}</span>
                <span>{w.because(r.reason)}</span>
              </li>
            ))}
          </ul>
        )}
        {view.not_kept > 0 ? <p className="help">{w.notKept(view.not_kept)}</p> : null}
        <p className="help">{w.approveWhere}</p>
      </section>
      <section aria-labelledby="writes-last">
        <h3 id="writes-last" className="caption">{w.last}</h3>
        {view.last.length === 0 ? <p className="help">{w.noneYet}</p> : (
          <ul className="plain writes-list">
            {view.last.map((l) => (
              <li key={`${l.id}:${String(l.at_ms)}`}>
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
