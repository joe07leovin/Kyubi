import type { DestinationView, SourcesView, SourceState } from '../api/types';
import type { FlowColumn, FlowLink, NodeState } from '../components/FlowMap';
import { en } from '../strings/en';
import { outputLive, type LiveState } from './liveState';
import { usePoll, useEngine, type Pages } from './engine';
const nodeStates: Record<SourceState, NodeState> = { up: 'ok', stale: 'warning', retrying: 'stopped', stopped: 'stopped', unknown: 'not_set_up' };
export const sourceNodeState = (state: SourceState): NodeState => nodeStates[state];
/** An output's node state, from the one state model (app/liveState.ts). */
const nodeOf = { flowing: 'ok', stale: 'warning', down: 'stopped', held: 'held', unknown: 'not_set_up', off: 'off' } as const satisfies Record<LiveState, NodeState>;
export function outputNodeState(output: DestinationView, now: number, staleAfter: number): NodeState {
  return nodeOf[outputLive(output, now, staleAfter)];
}
/** Whether this view of Kyubi is live: answering with fresh values, answering with old ones, or not answering. */
export type Connection = 'live' | 'stale' | 'offline';
/** Kyubi's own box as the screens show it: from whether it answers and how fresh its values are, never assumed. */
const boxStates = { live: 'ok', stale: 'warning', offline: 'stopped' } as const satisfies Record<Connection, NodeState>;
export const boxNodeState = (connection: Connection): NodeState => boxStates[connection];
/** A site as one node: stopped when any source or output is down or held (a fault), needing attention when any is stale or not known, else working. */
export function siteNodeState(view: SourcesView, outputs: readonly { readonly state: NodeState }[]): NodeState {
  const sources = view.sources.map((source) => sourceNodeState(source.state));
  const all = [...sources, ...outputs.map((output) => output.state)];
  if (all.includes('stopped') || all.includes('held')) { return 'stopped'; }
  return all.some((state) => state === 'warning' || state === 'not_set_up') ? 'warning' : 'ok';
}
export function useSite() { return usePoll((client, signal) => client.sources(signal), 'sources'); }
export function useReadings(source: string, pages: Pages, enabled = true) {
  const { settings } = useEngine();
  return usePoll((client, signal) => client.readings({ after: pages.after, limit: settings.page_items }, signal, source), JSON.stringify(['readings', source, pages.after, settings.page_items]), enabled);
}
export function siteName(view: SourcesView): string { return view.overview.site?.label ?? en.r2.unnamedSite; }
/**
 * A Nexo this box sends to, as the engine reports it; null while none is set up. The engine does
 * not report a Nexo link to the screens yet (the link runs beside the box), so Home passes null.
 */
export interface NexoLink { readonly id: string; readonly name: string; readonly state: NodeState; readonly outputs: readonly DestinationView[] }
type FlowNodeOf = import('../components/FlowMap').FlowNode;
/** A link drawn from the state of the node it leads to: a held output's link is held, never late. */
const linkOf = (state: NodeState): FlowLink['state'] => state === 'stopped' ? 'broken' : state === 'off' ? 'off' : state === 'held' ? 'held' : state === 'warning' ? 'late' : 'ok';
/** Where a Nexo is set up: Settings, until a screen of its own exists. */
export const NEXO_SETUP_HREF = '#/settings';
/**
 * All sites: each site, its Kyubi box, the Nexo in the middle and what leaves. A site's outputs
 * hang off that site's box (data never skips a box); enterprise outputs leave from the Nexo. The
 * Nexo column is always shown: without a Nexo it is one node in the not-set-up state, with no
 * links through it.
 */
function sitesFlow(view: SourcesView, outputs: readonly FlowNodeOf[], nexo: NexoLink | null, now: number, staleAfter: number, connection: Connection): { columns: readonly FlowColumn[]; links: readonly FlowLink[] } {
  const o = view.overview;
  const site = { id: `site:${o.site?.id ?? o.collector}`, name: siteName(view), subtitle: o.site?.purpose ?? en.r2.siteSetup, state: siteNodeState(view, outputs) } satisfies FlowNodeOf;
  const box = { id: `edge:${o.collector}`, name: o.collector, subtitle: en.r2.edge, state: boxNodeState(connection) } satisfies FlowNodeOf;
  const enterprise = (nexo?.outputs ?? []).map((output) => ({ id: `nexo-output:${output.id}`, name: output.id, subtitle: en.r2.outputSubtitle(output.profile.protocol, output.profile.address ?? en.r2.addressMissing), state: outputNodeState(output, now, staleAfter), warning: output.cause }) satisfies FlowNodeOf);
  const centre = nexo === null
    ? { id: 'nexo', name: en.r2.nexo, subtitle: en.r2.nexoNotSetUp, state: 'not_set_up', action: { label: en.r2.nexoSetUp, href: NEXO_SETUP_HREF } } satisfies FlowNodeOf
    : { id: `nexo:${nexo.id}`, name: nexo.name, subtitle: en.r2.nexo, state: nexo.state } satisfies FlowNodeOf;
  return {
    columns: [
      { id: 'sites', title: en.r2.sites, nodes: [site] },
      { id: 'boxes', title: en.r2.boxes, nodes: [box] },
      { id: 'nexo', title: en.r2.nexo, nodes: [centre] },
      { id: 'out', title: en.r2.outputs, nodes: [...outputs, ...enterprise] },
    ],
    links: [
      { id: `${site.id}>${box.id}`, from: site.id, to: box.id, state: linkOf(box.state) },
      ...outputs.map((output) => ({ id: output.id, from: box.id, to: output.id, state: linkOf(output.state) } satisfies FlowLink)),
      ...(nexo === null ? [] : [
        { id: `${box.id}>${centre.id}`, from: box.id, to: centre.id, state: linkOf(centre.state) } satisfies FlowLink,
        ...enterprise.map((output) => ({ id: output.id, from: centre.id, to: output.id, state: linkOf(output.state) } satisfies FlowLink)),
      ]),
    ],
  };
}
export function siteFlow(view: SourcesView, variant: 'sources' | 'sites', now: number, staleAfter: number, connection: Connection, nexo: NexoLink | null = null): { columns: readonly FlowColumn[]; links: readonly FlowLink[] } {
  const o = view.overview;
  const outputs = o.outputs.map((output) => ({ id: `output:${output.id}`, name: output.id, subtitle: en.r2.outputSubtitle(output.profile.protocol, output.profile.address ?? en.r2.addressMissing), state: outputNodeState(output, now, staleAfter), warning: output.cause }));
  if (variant === 'sites') { return sitesFlow(view, outputs, nexo, now, staleAfter, connection); }
  const inputs = view.sources.map((source) => ({ id: `source:${source.source}`, name: source.source, subtitle: source.profile === null ? en.r2.profileMissing : en.r2.sourceSubtitle(source.profile.tags, source.profile.protocol), state: sourceNodeState(source.state), warning: source.cause, since: source.down_since_ms === null ? null : en.r3.nothingSince(en.shortWhen(source.down_since_ms)) }));
  const edge = { id: `edge:${o.collector}`, name: en.r2.edge, subtitle: o.collector, state: boxNodeState(connection), stats: [
    { label: en.r2.runtimes, value: en.r3.connected(o.runtimes) }, { label: en.r2.named, value: en.count(o.named) }, { label: en.r2.assets, value: en.count(o.assets) },
    { label: en.r2.locally, value: o.log_bytes === null || o.capacity_bytes === null ? en.r2.unmeasured : en.r2.storage(o.log_bytes, o.capacity_bytes) },
    { label: en.r2.uplink, value: en.r2.notSetUp },
  ] } satisfies import('../components/FlowMap').FlowNode;
  return { columns: [{ id: 'sources', title: en.r2.sources, nodes: inputs }, { id: 'edge', title: en.r2.edge, nodes: [edge] }, { id: 'outputs', title: en.r2.outputs, nodes: outputs }], links: [
    ...inputs.map((source) => ({ id: source.id, from: source.id, to: edge.id, state: linkOf(source.state) } satisfies FlowLink)),
    ...outputs.map((output) => ({ id: output.id, from: edge.id, to: output.id, state: linkOf(output.state) } satisfies FlowLink)),
  ] };
}

/** Opens the existing gateway detail for one decision. */
export const writeReceiptHref = (id: string) => `#/site?tab=writes&write=${encodeURIComponent(id)}`;
