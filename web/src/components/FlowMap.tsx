import { useId, useRef, type ReactNode } from 'react';
import { useBoxes } from './useBoxes';
import { en } from '../strings/en';
import { EmptyState } from './EmptyState';
import { StatusBadge } from './StatusBadge';
import { tone } from './State';
import { StatsCard } from './StatsCard';
import type { Fact } from './DetailList';

export type NodeState = 'ok' | 'warning' | 'stopped' | 'not_set_up' | 'testing';
export type LinkState = 'ok' | 'broken' | 'late' | 'testing';
export interface FlowNode { readonly id: string; readonly name: string; readonly subtitle: string; readonly state: NodeState; readonly warning?: string | null; readonly stats?: readonly Fact[]; readonly since?: string | null }
export interface FlowColumn { readonly id: string; readonly title: string; readonly nodes: readonly FlowNode[] }
export interface FlowLink { readonly id: string; readonly from: string; readonly to: string; readonly state: LinkState }
export interface FlowMapProps { readonly columns: readonly FlowColumn[]; readonly links: readonly FlowLink[]; readonly selected: string; readonly onSelect: (id: string) => void; readonly children?: ReactNode }
const tones = { ok: 'ok', warning: 'warn', stopped: 'fault', not_set_up: 'none', testing: 'warn' } satisfies Record<NodeState, 'ok' | 'warn' | 'fault' | 'none'>;

export function NodeBox({ node, selected, onSelect }: { readonly node: FlowNode; readonly selected: string; readonly onSelect: (id: string) => void }) {
  return <div className={`node-box node-${node.state}`} {...tone(tones[node.state])} data-flow-node={node.id}>
    <button type="button" className="node-select" aria-pressed={selected === node.id} onClick={() => { onSelect(node.id); }}><strong>{node.name}</strong><span className="help">{node.subtitle}</span><StatusBadge tone={tones[node.state]} label={en.r2.flowStates[node.state]} /></button>
    {node.since ? <p className="help node-message">{node.since}</p> : null}
    {node.warning ? <p className="help node-message">{node.warning}</p> : null}
    {node.stats === undefined ? null : <StatsCard rows={node.stats} />}
  </div>;
}
interface Wire { readonly id: string; readonly path: string; readonly x: number; readonly y: number; readonly state: LinkState }
// The midpoint is geometry, not a configurable operational limit.
const HALVES = 2;
export function FlowMap({ columns, links, selected, onSelect, children }: FlowMapProps) {
  const root = useRef<HTMLDivElement>(null);
  const arrow = `arrow${useId().replace(/:/g, '')}`;
  const boxes = useBoxes(root, 'flow-node', [columns, links]);
  const wires: readonly Wire[] = links.flatMap((link) => {
    const from = boxes.get(link.from), to = boxes.get(link.to);
    if (from === undefined || to === undefined) { return []; }
    const x1 = from.right, y1 = (from.top + from.bottom) / HALVES;
    const x2 = to.left, y2 = (to.top + to.bottom) / HALVES;
    // v26 connectors: straight out, along one shared vertical bus halfway between the
    // columns, straight in with an arrowhead. Links between the same columns share the bus.
    const bus = (x1 + x2) / HALVES;
    return [{ id: link.id, state: link.state, path: `M ${String(x1)} ${String(y1)} H ${String(bus)} V ${String(y2)} H ${String(x2)}`, x: (x1 + bus) / HALVES, y: y1 }];
  });
  const names = new Map(columns.flatMap((column) => column.nodes.map((node) => [node.id, node.name])));
  return <>
    {names.size === 0 ? <EmptyState text={en.r2.flowEmpty} /> : <div className="flow-map-scroll"><div className="flow-headings">{columns.map((column) => <h3 key={column.id} className={`caption flow-heading${column.nodes.some((node) => node.stats !== undefined) ? ' flow-heading-stats' : ''}`}>{column.title}</h3>)}</div><div className="flow-map" ref={root}>
      <svg className="flow-wires" aria-hidden="true"><defs>{(['ok', 'broken', 'late', 'testing'] as const).map((state) => <marker key={state} id={`${arrow}-${state}`} className={`arrow arrow-${state}`} viewBox="0 0 8 8" refX="8" refY="4" markerWidth="8" markerHeight="8" markerUnits="userSpaceOnUse" orient="auto"><path d="M 0 0 L 8 4 L 0 8 Z" /></marker>)}</defs>{wires.map((wire) => <g key={wire.id} className={`wire wire-${wire.state}`}><path d={wire.path} markerEnd={`url(#${arrow}-${wire.state})`} />{wire.state === 'broken' ? <g className="wire-break" transform={`translate(${String(wire.x)} ${String(wire.y)})`}><path d="M -4 -4 L 4 4 M 4 -4 L -4 4" /></g> : null}</g>)}</svg>
      {columns.map((column) => <section key={column.id} className="flow-column" aria-label={column.title}>{column.nodes.map((node) => <NodeBox key={node.id} node={node} selected={selected} onSelect={onSelect} />)}</section>)}
    </div></div>}
    <ul className="sr-only" aria-label={en.r2.links}>{links.map((link) => <li key={link.id}>{en.r2.link(names.get(link.from) ?? link.from, names.get(link.to) ?? link.to, en.r2.linkStates[link.state])}</li>)}</ul>
    <div className="flow-legend"><span className="broken">{en.r3.broken}</span><span className="late">{en.r3.late}</span></div>
    {children}
  </>;
}
