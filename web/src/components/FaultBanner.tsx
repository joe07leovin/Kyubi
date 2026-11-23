import { useState } from 'react';
import { en } from '../strings/en';
import { DismissButton } from './DismissButton';
import { tone } from './State';
export interface Fault { readonly id: string; readonly name: string; readonly reason: string; readonly since: number | null; readonly reaches: string; readonly affectedOutputs?: readonly string[]; readonly action: { readonly label: string; readonly href: string } }
export type BannerState = { readonly kind: 'clear' } | { readonly kind: 'offline'; readonly lastAnswer: number | null } | { readonly kind: 'stale'; readonly at: number | null } | { readonly kind: 'faults'; readonly faults: readonly Fault[]; readonly warnings?: readonly Pick<Fault, 'id' | 'name' | 'reason'>[]; readonly impact?: string };
export function FaultBanner({ state, now, onDismiss }: { readonly state: BannerState; readonly now: number; readonly onDismiss?: () => void }) {
  const [expanded, setExpanded] = useState(false);
  if (state.kind === 'clear') { return null; }
  const first = state.kind === 'faults' ? state.faults[0] : undefined;
  const at = state.kind === 'offline' ? state.lastAnswer : state.kind === 'stale' ? state.at : first?.since ?? null;
  const title = state.kind === 'offline' ? en.unreachable.title : state.kind === 'stale' ? en.r2.oldView : en.r3.fault;
  return <section className="band" {...tone(state.kind === 'stale' ? 'warn' : 'fault')} role={state.kind === 'stale' ? 'status' : 'alert'} aria-label={state.kind === 'faults' ? en.r2.faultTitle : title}>
    <span className="mark" aria-hidden="true" />
    <div className="fault-copy"><p className="fault-headline"><strong>{title}</strong>{first === undefined ? null : <span>{en.r3.stoppedAt(first.name)}</span>}{at === null ? null : <time dateTime={new Date(at).toISOString()} title={en.when(at, now)}>{en.r3.at(en.shortWhen(at))}</time>}</p>
      <p className="fault-detail">{state.kind === 'offline' ? en.unreachable.body : state.kind === 'stale' ? en.r3.lastKnown : first?.reaches}</p>
      {state.kind !== 'faults' || (state.faults.length === 1 && (state.warnings?.length ?? 0) === 0) ? null : <><button type="button" className="linkish more-faults" aria-expanded={expanded} onClick={() => { setExpanded(!expanded); }}>{en.r3.more(state.faults.length + (state.warnings?.length ?? 0) - 1, state.faults.length, state.warnings?.length ?? 0)}</button>{expanded ? <ul className="fault-list">{[...state.faults, ...(state.warnings ?? [])].map((fault) => <li key={fault.id}>{fault.name}{en.r3.colon}{fault.reason}</li>)}</ul> : null}</>}
    </div>
    <div className="fault-actions">{state.kind !== 'faults' ? <button type="button" className="btn" data-primary onClick={() => { window.location.reload(); }}>{en.r3.retry}</button> : <><a href={state.impact ?? '#/'}>{en.r3.seeImpact}</a>{first === undefined ? null : <a className="btn" data-primary href={first.action.href}>{first.action.label}</a>}</>}</div>
    {onDismiss === undefined ? null : <DismissButton label={en.r3.hideFault} onClick={onDismiss} />}
  </section>;
}
