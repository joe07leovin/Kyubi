import { useState } from 'react';
import { en } from '../strings/en';
import { Banner } from './Banner';
import { Age } from './Age';
import { StatusBadge } from './StatusBadge';
export interface Fault { readonly id: string; readonly name: string; readonly reason: string; readonly since: number | null; readonly reaches: string; readonly action: { readonly label: string; readonly href: string } }
export type BannerState = { readonly kind: 'clear' } | { readonly kind: 'offline'; readonly lastAnswer: number | null } | { readonly kind: 'stale'; readonly at: number | null } | { readonly kind: 'faults'; readonly faults: readonly Fault[] };
export function FaultBanner({ state, now }: { readonly state: BannerState; readonly now: number }) {
  const [expanded, setExpanded] = useState(false);
  if (state.kind === 'clear') { return null; }
  if (state.kind === 'offline') { return <Banner tone="fault" title={en.unreachable.title}><p>{en.unreachable.body}</p>{state.lastAnswer === null ? null : <Age at={state.lastAnswer} now={now} />}</Banner>; }
  if (state.kind === 'stale') { return <Banner tone="warn" title={en.r2.oldView}>{state.at === null ? null : <Age at={state.at} now={now} />}</Banner>; }
  const first = state.faults[0];
  if (first === undefined) { return null; }
  const faults = expanded ? state.faults : [first];
  return <Banner tone="fault" title={en.r2.faultTitle}>
    <ul className="plain">{faults.map((fault) => <li key={fault.id}><div className="line"><StatusBadge tone="fault" label={fault.name} /><span>{fault.reason}</span>{fault.since === null ? null : <Age at={fault.since} now={now} />}</div><p className="help">{fault.reaches}</p></li>)}</ul>
    <a className="btn-2" href={first.action.href}>{first.action.label}</a>
    {state.faults.length > 1 ? <button type="button" className="linkish" aria-expanded={expanded} onClick={() => { setExpanded(!expanded); }}>{en.r2.more(state.faults.length - 1)}</button> : null}
  </Banner>;
}
