// The site's sources and outputs as flow ends: one box, one arrow and one state each.
import type { DestinationView, SourceView } from '../../api/types';
import { allWorking, counts, outputLive, sourceLive } from '../../app/liveState';
import type { EndState, FlowEnd } from '../../components/SiteFlow';
import { en } from '../../strings/en';


/** A source as its box; a last reading older than the stale time is stale, never flowing. */
export const sourceEnd = (source: SourceView, now: number, staleAfter: number): FlowEnd => {
  const state: EndState = sourceLive(source, now, staleAfter);
  const at = state === 'down' ? source.down_since_ms ?? source.last_received_ms : source.last_received_ms;
  return { id: `source:${source.source}`, name: source.source, kind: source.profile?.protocol ?? en.r2.profileMissing, icon: source.profile?.presentation?.icon, state, note: at === null && state !== 'down' ? en.site.never : '', at, now };
};

export const outputEnd = (output: DestinationView, now: number, staleAfter: number): FlowEnd => {
  const state: EndState = outputLive(output, now, staleAfter);
  const note = output.backlog !== null && output.backlog > 0 ? en.site.waiting(output.backlog) : '';
  return { id: `output:${output.id}`, name: output.id, kind: output.profile.protocol, icon: output.profile.presentation?.icon, state, note, at: output.at_ms, now };
};

/** "1 failing", "2 stale", "1 not known" or "all working": the side's state in a few words.
 * "All working" only when every one is flowing (UX-01). */
export function sideSummary(ends: readonly FlowEnd[]): string {
  const c = counts(ends.map((e) => e.state));
  if (c.all === 0) { return ''; }
  if (allWorking(c)) { return en.site.allWell; }
  return en.list([
    ...(c.down > 0 ? [en.site.failing(c.down)] : []),
    ...(c.held > 0 ? [en.site.held(c.held)] : []),
    ...(c.stale > 0 ? [en.site.stale(c.stale)] : []),
    ...(c.unknown > 0 ? [en.site.notKnown(c.unknown)] : []),
    ...(c.off > 0 ? [en.site.notStarted(c.off)] : []),
  ]);
}

/** The badge tone for a box's state. */
export const tone = (state: EndState) => (state === 'flowing' ? 'ok' : state === 'stale' || state === 'held' ? 'warn' : state === 'down' ? 'fault' : 'none');
