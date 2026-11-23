// The site's sources and outputs as flow ends: one box, one arrow and one state each.
import type { DestinationView, SourceView } from '../../api/types';
import { outputNodeState } from '../../app/site';
import type { EndState, FlowEnd } from '../../components/SiteFlow';
import { isOld } from '../../components/Age';
import { en } from '../../strings/en';

const sourceStates = { up: 'flowing', stale: 'stale', retrying: 'down', stopped: 'down', unknown: 'unknown' } as const satisfies Record<SourceView['state'], EndState>;
const outputStates = { ok: 'flowing', warning: 'stale', stopped: 'down', not_set_up: 'unknown', testing: 'off' } as const satisfies Record<ReturnType<typeof outputNodeState>, EndState>;

/** A source as its box; a last reading older than the stale time is stale, never flowing. */
export const sourceEnd = (source: SourceView, now: number, staleAfter: number): FlowEnd => {
  const said: EndState = source.profile !== null && !source.profile.enabled ? 'off' : sourceStates[source.state];
  const state: EndState = said === 'flowing' && isOld(source.last_received_ms, now, staleAfter) ? 'stale' : said;
  const note = state === 'down' && source.down_since_ms !== null ? en.site.since(en.at24(source.down_since_ms, now))
    : source.last_received_ms === null ? en.site.never : en.site.ago(now - source.last_received_ms);
  return { id: `source:${source.source}`, name: source.source, kind: source.profile?.protocol ?? en.r2.profileMissing, icon: source.profile?.presentation?.icon, state, note };
};

export const outputEnd = (output: DestinationView, now: number): FlowEnd => {
  const state = outputStates[outputNodeState(output)];
  const note = output.backlog !== null && output.backlog > 0 ? en.site.waiting(output.backlog)
    : output.at_ms === null ? en.site.states[state] : en.site.ago(now - output.at_ms);
  return { id: `output:${output.id}`, name: output.id, kind: output.profile.protocol, icon: output.profile.presentation?.icon, state, note };
};

/** "1 failing", "2 stale" or "all working": the side's state in a few words. */
export function sideSummary(ends: readonly FlowEnd[], hidden: number): string {
  const down = ends.filter((e) => e.state === 'down').length;
  const stale = ends.filter((e) => e.state === 'stale').length;
  if (down > 0) { return en.site.failing(down); }
  if (stale > 0) { return en.site.stale(stale); }
  return hidden === 0 && ends.length > 0 && ends.every((end) => end.state === 'flowing') ? en.site.allWell : '';
}

/** The badge tone for a box's state. */
export const tone = (state: EndState) => (state === 'flowing' ? 'ok' : state === 'stale' ? 'warn' : state === 'down' ? 'fault' : 'none');
