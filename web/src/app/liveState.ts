// One honest state model for sources and outputs (UX-01, owner review 2026-11-23): Site, Set-up
// and Home all say the same thing from the same evidence. "Reading" or "sending" only from a
// fresh delivery (within the stale time); a connection with no delivery yet is "not known",
// never "working"; off is off; an output that cannot start yet is held, with why, and starts on
// its own once that is fixed. Nothing here is a guess from configuration alone.
import type { DestinationView, OutputFlowView, SourceFlowView, SourceView } from '../api/types';
import { isOld } from '../components/Age';

export type LiveState = 'flowing' | 'stale' | 'down' | 'held' | 'off' | 'unknown';

const fromSource = { up: 'flowing', stale: 'stale', retrying: 'down', stopped: 'down', unknown: 'unknown' } as const satisfies Record<SourceView['state'], LiveState>;

/** A source: what its runtime says, and flowing only while its last reading is fresh. */
export function sourceLive(source: SourceView, now: number, staleAfter: number): LiveState {
  if (source.profile !== null && !source.profile.enabled) { return 'off'; }
  const said = fromSource[source.state];
  if (said !== 'flowing') { return said; }
  if (source.last_received_ms === null) { return 'unknown'; }
  return isOld(source.last_received_ms, now, staleAfter) ? 'stale' : 'flowing';
}

/** An output: sending only from a fresh delivery; waiting records make it late; never started
 * (or never delivered) is not known; held (it cannot start yet, and says why) is its own state. */
export function outputLive(output: DestinationView, now: number, staleAfter: number): LiveState {
  if (!output.profile.enabled) { return 'off'; }
  if (output.state === 'held') { return 'held'; }
  if (output.cause !== null || output.state === 'down' || output.state === 'stopped') { return 'down'; }
  if (output.state === null || output.at_ms === null) { return 'unknown'; }
  if (output.backlog !== null && output.backlog > 0) { return 'stale'; }
  return isOld(output.at_ms, now, staleAfter) ? 'stale' : 'flowing';
}

/** A running source in set-up, from the flows read side: connected and fresh, or not. */
export function sourceFlowLive(flow: SourceFlowView, now: number, staleAfter: number): LiveState {
  if (flow.connected_since_ms === null) { return 'down'; }
  if (flow.last_reading_ms === null) { return 'unknown'; }
  return isOld(flow.last_reading_ms, now, staleAfter) ? 'stale' : 'flowing';
}

/** A running output in set-up, from the flows read side: sending only while records go out. */
export function outputFlowLive(flow: OutputFlowView): LiveState {
  return flow.records_per_second !== null && flow.records_per_second > 0 ? 'flowing' : 'unknown';
}

/** A side in a few words' worth of counts: failing first, then late, then not known; "all
 * working" only when every one is flowing. */
export interface LiveCounts { readonly down: number; readonly held: number; readonly stale: number; readonly unknown: number; readonly off: number; readonly all: number }
export function counts(states: readonly LiveState[]): LiveCounts {
  const n = (s: LiveState) => states.filter((x) => x === s).length;
  return { down: n('down'), held: n('held'), stale: n('stale'), unknown: n('unknown'), off: n('off'), all: states.length };
}
export const allWorking = (c: LiveCounts) => c.all > 0 && c.down + c.held + c.stale + c.unknown + c.off === 0;
