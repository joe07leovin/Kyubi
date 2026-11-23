import { useEffect } from 'react';
import { usePreferences } from '../components/Preferences';
import { FaultBanner, type BannerState, type Fault } from '../components/FaultBanner';
import { isOld } from '../components/Age';
import { en } from '../strings/en';
import { useReachability, useEngine, usePages, usePoll } from './engine';
import { useUrlState, useLocationHash } from './url';
import { outputNodeState, useSite, useReadings } from './site';
/** Screens that show a fault as a banner (owner 2026-11-22): Home and Site; elsewhere the Site
 * rail item carries a red dot. Kyubi not answering, or every value old, still shows on every screen. */
const BANNER_SCREENS = new Set(['#/', '#/site']);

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
  let state: BannerState = { kind: 'clear' };
  const now = site.kind === 'ready' ? site.at : reach.lastAnswer ?? 0;
  if (site.kind === 'ready') {
    const view = site.data;
    const faults: Fault[] = view.sources.filter((source) => source.state === 'stopped' || source.state === 'retrying').map((source) => ({ id: source.source, name: source.source, reason: source.cause ?? en.sources.state[source.state], since: source.down_since_ms, affectedOutputs: view.overview.outputs.map((output) => output.id), reaches: `${en.r2.routing} ${en.list(view.overview.outputs.map((output) => output.id))}`, action: { label: en.r2.openSource, href: `#/site?tab=in&selected=${encodeURIComponent(`source:${source.source}`)}` } }));
    for (const output of view.overview.outputs) {
      if (outputNodeState(output, now, settings.stale_after_ms) === 'stopped') { faults.push({ id: `output:${output.id}`, name: output.id, reason: output.cause ?? en.r2.stopped, since: null, reaches: view.overview.collector, action: { label: en.r2.openOutputs, href: `#/site?tab=out&selected=${encodeURIComponent(`output:${output.id}`)}` } }); }
    }
    if (faults.length > 0) {
      const warnings = [
        ...view.sources.filter((source) => source.state === 'stale' || source.state === 'unknown').map((source) => ({ id: source.source, name: source.source, reason: source.cause ?? en.sources.state[source.state] })),
        ...view.overview.outputs.filter((output) => outputNodeState(output, now, settings.stale_after_ms) === 'warning').map((output) => ({ id: `output:${output.id}`, name: output.id, reason: output.cause ?? en.r3.late })),
      ];
      state = { kind: 'faults', faults, warnings, impact: `#/?selected=${encodeURIComponent(`site:${view.overview.site?.id ?? view.overview.collector}`)}` };
    }
    else if (isOld(view.sampled_ms, site.at, settings.stale_after_ms)) { state = { kind: 'stale', at: view.sampled_ms }; }
  }
  const visibleReadings = readings.kind === 'ready' ? readings.data.page.items : measures.kind === 'ready' ? measures.data.page.items.flatMap((item) => item.reading === null ? [] : [item.reading]) : [];
  if (state.kind === 'clear' && visibleReadings.length > 0 && visibleReadings.every((reading) => reading.gap === null && isOld(reading.at_ms, now, settings.stale_after_ms))) { state = { kind: 'stale', at: Math.max(...visibleReadings.flatMap((reading) => reading.at_ms === null ? [] : [reading.at_ms])) }; }
  if (reach.offline) { state = { kind: 'offline', lastAnswer: reach.lastAnswer }; }
  const signature = JSON.stringify(state);
  const preferences = usePreferences();
  // A fault bands Home and Site only; Kyubi not answering or every value old bands every screen.
  // A set-up step opened as its own page (from=setup) carries the step band: the only band there.
  const [from] = useUrlState('from');
  const here = from !== 'setup' && (BANNER_SCREENS.has(route ?? '') || state.kind !== 'faults');
  const visible = here && state.kind !== 'clear' && preferences.dismissedFault !== signature;
  return { state, now, visible, ready: site.kind === 'ready', dismiss: () => { preferences.dismissFault(signature); } };
}
export function Faults() {
  const attention = useAttention();
  const { dismissedFault, dismissFault } = usePreferences();
  useEffect(() => { if (attention.ready && attention.state.kind === 'clear' && dismissedFault !== null) { dismissFault(null); } }, [attention.ready, attention.state.kind, dismissedFault, dismissFault]);
  return attention.visible ? <FaultBanner state={attention.state} now={attention.now} onDismiss={attention.dismiss} /> : null;
}
