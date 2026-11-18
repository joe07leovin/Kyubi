import type { ReactNode } from 'react';
import type { SourcesView } from '../api/types';
import { en } from '../strings/en';
import { Age, isOld } from './Age';
import { Banner } from './Banner';
import { StatusBadge } from './StatusBadge';

/** Local evidence only: never infer effects at other sites or claim a stale source is up. */
export function SourceFaults({ view, now, staleAfter, actions }: { readonly view: SourcesView; readonly now: number; readonly staleAfter: number; readonly actions?: ReactNode }) {
  const down = view.sources.filter((source) => source.state !== 'up');
  return <>
    {isOld(view.sampled_ms, now, staleAfter) ? <Banner tone="warn" title={en.sources.oldStatus} /> : null}
    {down.length === 0 ? null : <Banner tone={down.some((source) => source.state === 'stopped' || source.state === 'retrying') ? 'fault' : 'warn'} title={en.home.stopped}>
      <ul className="plain" aria-label={en.home.notReading}>{down.map((source) => <li key={source.source} className="fault-line">
        <strong>{source.source}</strong><StatusBadge tone={source.state === 'stale' || source.state === 'unknown' ? 'warn' : 'fault'} label={en.sources.state[source.state]} />
        {source.cause === null ? null : <span>{source.cause}</span>}
        {source.down_since_ms === null ? null : <span className="line"><span>{en.sources.columns.since}</span><Age at={source.down_since_ms} now={now} /></span>}
      </li>)}</ul>
      <p className="help">{en.home.impactUnknown}</p>
      {actions}
    </Banner>}
  </>;
}
