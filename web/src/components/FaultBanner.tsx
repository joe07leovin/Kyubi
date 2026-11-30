import { useState } from 'react';
import type { Fault, NotificationState } from '../lib/notifications';
import { en } from '../strings/en';
import { DismissButton } from './DismissButton';
import { tone } from './State';

/** A notice the banner can carry: open faults, or the whole view not being live. */
export type BannerState = Exclude<NotificationState, { readonly kind: 'clear' }>;

/**
 * The one banner (design skill, banners): the most severe thing open. Faults: what stopped, since
 * when, what it reaches and the one action, the rest folded under "Show N more". Kyubi not
 * answering, or every value old: what is wrong and Try again, which asks the engine again (the
 * page stays). A close x only where the screen passes one (faults; the whole view not being live
 * is never hidden). A held output reads held until fixed with its cause, never "stopped".
 */
export function FaultBanner({ state, now, onDismiss, onRetry }: { readonly state: BannerState; readonly now: number; readonly onDismiss?: (() => void) | undefined; readonly onRetry?: (() => void) | undefined }) {
  const [expanded, setExpanded] = useState(false);
  const faults = state.kind === 'faults' ? state.faults : [];
  const warnings = state.kind === 'faults' ? state.warnings ?? [] : [];
  const first = faults[0];
  const at = state.kind === 'offline' ? state.lastAnswer : state.kind === 'stale' ? state.at : first?.since ?? null;
  const title = state.kind === 'offline' ? en.unreachable.title : state.kind === 'stale' ? en.r2.oldView : en.r3.fault;
  const rest = faults.length + warnings.length - 1;
  return <section className="band" {...tone(state.kind === 'stale' ? 'warn' : 'fault')} role={state.kind === 'stale' ? 'status' : 'alert'} aria-label={state.kind === 'faults' ? en.r2.faultTitle : title}>
    <span className="mark" aria-hidden="true" />
    <div className="fault-copy">
      <p className="fault-headline"><strong>{title}</strong>{first === undefined ? null : <span>{first.held === true ? first.name : en.r3.stoppedAt(first.name)}</span>}{at === null ? null : <time dateTime={new Date(at).toISOString()} title={en.when(at, now)}>{en.r3.at(en.shortWhen(at))}</time>}</p>
      <p className="fault-detail">{state.kind === 'offline' ? en.unreachable.body : state.kind === 'stale' ? en.r3.lastKnown : first === undefined ? null : <><span className="fault-cause">{en.r3.cause(first.reason)}</span>{' '}<span className="fault-reaches">{first.reaches}</span></>}</p>
      {rest <= 0 ? null : <>
        <button type="button" className="linkish more-faults" aria-expanded={expanded} onClick={() => { setExpanded(!expanded); }}>{en.r3.more(rest, faults.length, warnings.length)}</button>
        {expanded ? <ul className="fault-list">{[...faults.slice(1), ...warnings].map((fault) => <li key={fault.id}>{fault.name}{en.r3.colon}{fault.reason}</li>)}</ul> : null}
      </>}
    </div>
    <div className="fault-actions">{state.kind !== 'faults'
      ? onRetry === undefined ? null : <button type="button" className="btn" data-primary onClick={onRetry}>{en.r3.retry}</button>
      : first === undefined ? null : <><a href={state.impact ?? '#/'}>{en.r3.seeImpact}</a><a className="btn" data-primary href={first.action.href}>{first.action.label}</a></>}</div>
    {onDismiss === undefined ? null : <DismissButton label={en.r3.hideFault} onClick={onDismiss} />}
  </section>;
}

/** What one dismissal is kept under: the fault and since when, so a new fault or a later stop shows again. */
const faultKey = (fault: Pick<Fault, 'id' | 'since'>): string => JSON.stringify([fault.id, fault.since]);
/** The keys a dismissal keeps: the faults open now and nothing older, so the kept list never grows. */
export const faultKeys = (state: NotificationState): readonly string[] => state.kind === 'faults' ? state.faults.map(faultKey) : [];
/**
 * Whether this viewer has closed every open fault (per fault): a fault not closed, a new id or a
 * later time for the same one, shows the banner again. Only the banner hides; counts stay.
 */
export const faultsDismissed = (state: NotificationState, dismissed: readonly string[]): boolean => {
  const open = faultKeys(state);
  return open.length > 0 && open.every((key) => dismissed.includes(key));
};
