import type { SourceView } from '../api/types';
import type { Fault, NotificationState } from '../lib/notifications';
import { isOld } from '../components/Age';
import { en } from '../strings/en';
import { useReachability, useEngine, usePages, usePoll } from './engine';
import { useUrlState, useLocationHash } from './url';
import { outputNodeState, useSite, useReadings, type Connection } from './site';

/**
 * An output stopped, or held until its cause is fixed (by the engine, or its map no longer
 * fitting), as a fault (design system); what it reaches is said in plant words. `since` is the
 * engine's start of this fault, so a later stop of the same output is a new fault.
 */
export function outputFault(id: string, cause: string, held: boolean, since: number | null): Fault {
  return { id: `output:${id}`, name: id, reason: held ? en.r3.heldBecause(cause) : cause, held, since, reaches: en.r3.outputReaches(id), action: { label: en.r2.openOutputs, href: `#/site?tab=out&selected=${encodeURIComponent(`output:${id}`)}` } };
}

/** A stopped or retrying source as a fault, from the engine's start of this outage; every reading goes to the running outputs. */
export function sourceFault(source: Pick<SourceView, 'source' | 'state' | 'cause' | 'down_since_ms'>, running: readonly string[]): Fault {
  return { id: source.source, name: source.source, reason: source.cause ?? en.sources.state[source.state], since: source.down_since_ms, affectedOutputs: running, reaches: `${en.r2.routing} ${en.list(running)}`, action: { label: en.r2.openSource, href: `#/site?tab=in&selected=${encodeURIComponent(`source:${source.source}`)}` } };
}

export function useAttention() {
  const [site] = useSite();
  const reach = useReachability();
  const { settings } = useEngine();
  const route = useLocationHash().split('?')[0];
  const [shownBox] = useUrlState('selected');
  const shownSource = shownBox.startsWith('source:') ? shownBox.slice('source:'.length) : '';
  const [node] = useUrlState('node');
  const [tab] = useUrlState('tab', 'plant');
  const readingPages = usePages('readings'), measurePages = usePages('measures');
  const [readings] = useReadings(shownSource, readingPages, route === '#/site' && tab === 'in' && shownSource !== '');
  const [measures] = usePoll((client, signal) => client.measures(node, { after: measurePages.after, limit: settings.page_items }, signal), JSON.stringify(['measures', node, measurePages.after, settings.page_items]), route === '#/model' && tab === 'plant' && node !== '');
  // A held output (its map no longer fits its target) is a fault: nothing reaches it (blocker 4).
  const [contracts] = usePoll((client, signal) => client.outputContracts(signal), 'output-contracts');
  let state: NotificationState = { kind: 'clear' };
  const now = site.kind === 'ready' ? site.at : reach.lastAnswer ?? 0;
  if (site.kind === 'ready') {
    const view = site.data;
    // Every reading goes to every running output (the output's map picks the parts); one switched
    // off gets nothing anyway, so it is not counted as reached.
    const running = view.overview.outputs.filter((output) => output.profile.enabled).map((output) => output.id);
    const faults: Fault[] = view.sources.filter((source) => source.state === 'stopped' || source.state === 'retrying').map((source) => sourceFault(source, running));
    if (view.overview.intake_paused_since_ms !== null) { faults.push({ id: 'storage', name: en.r2.diskLowName, reason: en.r2.diskLow(view.overview.set_aside_values, view.overview.reserve_bytes), says: `${en.r2.diskLowName}: ${en.r2.diskLow(view.overview.set_aside_values, view.overview.reserve_bytes)} ${en.r2.diskLowReaches}`, since: view.overview.intake_paused_since_ms, reaches: en.r2.diskLowReaches, action: { label: en.r2.openStorage, href: '#/site?tab=kept' } }); }
    for (const output of view.overview.outputs) {
      const node = outputNodeState(output, now, settings.stale_after_ms);
      if (node === 'stopped' || node === 'held') { faults.push(outputFault(output.id, output.cause ?? (node === 'held' ? en.r2.notKnown : en.r2.stopped), node === 'held', output.down_since_ms)); }
    }
    for (const held of contracts.kind === 'ready' ? contracts.data.outputs.filter((c) => c.paused !== null) : []) {
      if (!faults.some((fault) => fault.id === `output:${held.output}`)) { faults.push(outputFault(held.output, held.paused ?? en.r2.notKnown, true, held.paused_since_ms)); }
    }
    const warnings = [
      ...view.sources.filter((source) => source.state === 'stale' || source.state === 'unknown').map((source) => ({ id: source.source, name: source.source, reason: source.cause ?? en.sources.state[source.state] })),
      ...view.overview.outputs.flatMap((output) => outputNodeState(output, now, settings.stale_after_ms) === 'warning' ? [{ id: `output:${output.id}`, name: output.id, reason: output.cause ?? en.r3.late }] : []),
    ];
    const impact = `#/?selected=${encodeURIComponent(`site:${view.overview.site?.id ?? view.overview.collector}`)}`;
    // Faults first; a whole view gone old next; warnings on their own when nothing worse is open.
    if (faults.length > 0) { state = { kind: 'faults', faults, warnings, impact }; }
    else if (isOld(view.sampled_ms, site.at, settings.stale_after_ms)) { state = { kind: 'stale', at: view.sampled_ms }; }
    else if (warnings.length > 0) { state = { kind: 'faults', faults: [], warnings, impact }; }
  }
  const visibleReadings = readings.kind === 'ready' ? readings.data.page.items : measures.kind === 'ready' ? measures.data.page.items.flatMap((item) => item.reading === null ? [] : [item.reading]) : [];
  if (state.kind === 'clear' && visibleReadings.length > 0 && visibleReadings.every((reading) => reading.gap === null && isOld(reading.at_ms, now, settings.stale_after_ms))) { state = { kind: 'stale', at: Math.max(...visibleReadings.flatMap((reading) => reading.at_ms === null ? [] : [reading.at_ms])) }; }
  if (reach.offline) { state = { kind: 'offline', lastAnswer: reach.lastAnswer }; }
  const connection: Connection | null = state.kind === 'offline' ? 'offline'
    : site.kind !== 'ready' ? null
    : state.kind === 'stale' || isOld(site.data.sampled_ms, site.at, settings.stale_after_ms) ? 'stale' : 'live';
  // Ready once the held outputs are known too, so a first look never reads as a new fault.
  return { state, now, ready: site.kind === 'ready' && contracts.kind !== 'loading', connection };
}
