import { FaultBanner, type BannerState, type Fault } from '../components/FaultBanner';
import { isOld } from '../components/Age';
import { en } from '../strings/en';
import { useReachability, useEngine, usePages, usePoll } from './engine';
import { useUrlState, useLocationHash } from './url';
import { outputNodeState, useSite, useReadings } from './site';
export function Faults() {
  const [site] = useSite();
  const reach = useReachability();
  const { settings } = useEngine();
  const route = useLocationHash().split('?')[0];
  const [row] = useUrlState('row');
  const [node] = useUrlState('node');
  const [tab] = useUrlState('tab', 'plant');
  const readingPages = usePages('readings'), measurePages = usePages('measures');
  const [readings] = useReadings(row, readingPages, route === '#/sources' && row !== '');
  const [measures] = usePoll((client, signal) => client.measures(node, { after: measurePages.after, limit: settings.page_items }, signal), JSON.stringify(['measures', node, measurePages.after, settings.page_items]), route === '#/model' && tab === 'plant' && node !== '');
  let state: BannerState = { kind: 'clear' };
  const now = site.kind === 'ready' ? site.at : reach.lastAnswer ?? 0;
  if (site.kind === 'ready') {
    const view = site.data;
    const faults: Fault[] = view.sources.filter((source) => source.state === 'stopped' || source.state === 'retrying').map((source) => ({ id: source.source, name: source.source, reason: source.cause ?? en.sources.state[source.state], since: source.down_since_ms, reaches: `${en.r2.routing} ${en.list(view.overview.outputs.map((output) => output.id))}`, action: { label: en.r2.openSource, href: `#/sources?row=${encodeURIComponent(source.source)}` } }));
    for (const output of view.overview.outputs) {
      if (outputNodeState(output) === 'stopped') { faults.push({ id: `output:${output.id}`, name: output.id, reason: output.cause ?? en.r2.stopped, since: output.at_ms, reaches: view.overview.collector, action: { label: en.r2.openOutputs, href: '#/outputs' } }); }
    }
    if (faults.length > 0) { state = { kind: 'faults', faults }; }
    else if (isOld(view.sampled_ms, site.at, settings.stale_after_ms)) { state = { kind: 'stale', at: view.sampled_ms }; }
  }
  const visible = readings.kind === 'ready' ? readings.data.page.items : measures.kind === 'ready' ? measures.data.page.items.flatMap((item) => item.reading === null ? [] : [item.reading]) : [];
  if (state.kind === 'clear' && visible.length > 0 && visible.every((reading) => reading.gap === null && isOld(reading.at_ms, now, settings.stale_after_ms))) { state = { kind: 'stale', at: Math.max(...visible.flatMap((reading) => reading.at_ms === null ? [] : [reading.at_ms])) }; }
  if (reach.offline) { state = { kind: 'offline', lastAnswer: reach.lastAnswer }; }
  return <FaultBanner state={state} now={now} />;
}
