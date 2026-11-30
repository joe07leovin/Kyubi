import { useId, useRef, type ReactNode } from 'react';
import { useBoxes } from './useBoxes';
import { en } from '../strings/en';
import { EmptyState } from './EmptyState';
import { tone } from './State';
import { StatsCard } from './StatsCard';
import type { Fact } from './DetailList';

export type NodeState = 'ok' | 'warning' | 'held' | 'stopped' | 'not_set_up' | 'off';
export type LinkState = 'ok' | 'broken' | 'late' | 'held' | 'off';
export interface FlowNode { readonly id: string; readonly name: string; readonly subtitle: string; readonly state: NodeState; readonly warning?: string | null; readonly stats?: readonly Fact[]; readonly since?: string | null; readonly action?: { readonly label: string; readonly href: string } }
export interface FlowColumn { readonly id: string; readonly title: string; readonly nodes: readonly FlowNode[] }
export interface FlowLink { readonly id: string; readonly from: string; readonly to: string; readonly state: LinkState }
export interface FlowMapProps { readonly columns: readonly FlowColumn[]; readonly links: readonly FlowLink[]; readonly selected: string; readonly onSelect: (id: string) => void; readonly children?: ReactNode }
const tones = { ok: 'ok', warning: 'warn', held: 'fault', stopped: 'fault', not_set_up: 'none', off: 'none' } satisfies Record<NodeState, 'ok' | 'warn' | 'fault' | 'none'>;

/**
 * One box of the map. Its state is its ground's tint only (design system: states by tint, never a
 * badge or border; owner 2026-11-30: the banner and the detail already say it in words); a screen
 * reader hears the state as part of the box's name.
 */
export function NodeBox({ node, selected, onSelect }: { readonly node: FlowNode; readonly selected: string; readonly onSelect: (id: string) => void }) {
  return <div className={`node-box node-${node.state}`} {...tone(tones[node.state])} data-flow-node={node.id}>
    <button type="button" className="node-select" aria-pressed={selected === node.id} onClick={() => { onSelect(node.id); }}><strong>{node.name}</strong><span className="help">{node.subtitle}</span><span className="sr-only">{en.r2.flowStates[node.state]}</span></button>
    {node.since ? <p className="help node-message">{node.since}</p> : null}
    {node.warning ? <p className="help node-message">{node.warning}</p> : null}
    {node.stats === undefined ? null : <StatsCard rows={node.stats} />}
    {node.action === undefined ? null : <a className="node-action" href={node.action.href}>{node.action.label}</a>}
  </div>;
}
interface Wire { readonly id: string; readonly path: string; readonly x: number; readonly y: number; readonly state: LinkState }
// The midpoint is geometry, not a configurable operational limit.
const HALVES = 2;
export function FlowMap({ columns, links, selected, onSelect, children }: FlowMapProps) {
  const root = useRef<HTMLDivElement>(null);
  const arrow = `arrow${useId().replace(/:/g, '')}`;
  const boxes = useBoxes(root, 'flow-node', [columns, links]);
  const columnOf = new Map(columns.flatMap((column, index) => column.nodes.map((node) => [node.id, index] as const)));
  const span = (index: number) => {
    const sides = (columns[index]?.nodes ?? []).flatMap((node) => { const box = boxes.get(node.id); return box === undefined ? [] : [box]; });
    return sides.length === 0 ? null : { left: Math.min(...sides.map((b) => b.left)), right: Math.max(...sides.map((b) => b.right)), bottom: Math.max(...sides.map((b) => b.bottom)) };
  };
  const skips = (link: FlowLink) => Math.abs((columnOf.get(link.to) ?? 0) - (columnOf.get(link.from) ?? 0)) > 1;
  const wires: readonly Wire[] = links.flatMap((link) => {
    const from = boxes.get(link.from), to = boxes.get(link.to);
    if (from === undefined || to === undefined) { return []; }
    const x1 = from.right, y1 = (from.top + from.bottom) / HALVES;
    const x2 = to.left, y2 = (to.top + to.bottom) / HALVES;
    const a = columnOf.get(link.from) ?? 0, b = columnOf.get(link.to) ?? 0;
    const next = span(a + 1), before = span(b - 1);
    if (skips(link) && next !== null && before !== null) {
      // A link that passes a column never crosses its nodes: out to the first bus, down below
      // the passed columns, along under them, up the last bus and in. Data never seems to go
      // through a node it does not go through.
      const passed = Array.from({ length: b - a - 1 }, (_, i) => span(a + 1 + i)).flatMap((s) => s === null ? [] : [s]);
      const busA = (x1 + next.left) / HALVES, busB = (before.right + x2) / HALVES;
      const lane = Math.max(...passed.map((s) => s.bottom)) + (busA - x1);
      return [{ id: link.id, state: link.state, path: `M ${String(x1)} ${String(y1)} H ${String(busA)} V ${String(lane)} H ${String(busB)} V ${String(y2)} H ${String(x2)}`, x: (x1 + busA) / HALVES, y: y1 }];
    }
    // v26 connectors: straight out, along one shared vertical bus halfway between the
    // columns, straight in with an arrowhead. Links between the same columns share the bus.
    const bus = (x1 + x2) / HALVES;
    return [{ id: link.id, state: link.state, path: `M ${String(x1)} ${String(y1)} H ${String(bus)} V ${String(y2)} H ${String(x2)}`, x: (x1 + bus) / HALVES, y: y1 }];
  });
  const names = new Map(columns.flatMap((column) => column.nodes.map((node) => [node.id, node.name])));
  return <>
    {names.size === 0 ? <EmptyState text={en.r2.flowEmpty} /> : <div className="flow-map-scroll"><div className="flow-headings">{columns.map((column) => <h3 key={column.id} className={`caption flow-heading${column.nodes.some((node) => node.stats !== undefined) ? ' flow-heading-stats' : ''}`}>{column.title}</h3>)}</div><div className={links.some(skips) ? 'flow-map flow-map-routed' : 'flow-map'} ref={root}>
      <svg className="flow-wires" aria-hidden="true"><defs>{(['ok', 'broken', 'late', 'held', 'off'] as const).map((state) => <marker key={state} id={`${arrow}-${state}`} className={`arrow arrow-${state}`} viewBox="0 0 8 8" refX="8" refY="4" markerWidth="8" markerHeight="8" markerUnits="userSpaceOnUse" orient="auto"><path d="M 0 0 L 8 4 L 0 8 Z" /></marker>)}</defs>{wires.map((wire) => <g key={wire.id} className={`wire wire-${wire.state}`}><path d={wire.path} markerEnd={`url(#${arrow}-${wire.state})`} />{wire.state === 'broken' ? <g className="wire-break" transform={`translate(${String(wire.x)} ${String(wire.y)})`}><path d="M -4 -4 L 4 4 M 4 -4 L -4 4" /></g> : null}</g>)}</svg>
      {columns.map((column) => <section key={column.id} className="flow-column" aria-label={column.title}>{column.nodes.map((node) => <NodeBox key={node.id} node={node} selected={selected} onSelect={onSelect} />)}</section>)}
    </div></div>}
    <ul className="sr-only" aria-label={en.r2.links}>{links.map((link) => <li key={link.id}>{en.r2.link(names.get(link.from) ?? link.from, names.get(link.to) ?? link.to, en.r2.linkStates[link.state])}</li>)}</ul>
    <div className="flow-legend"><span className="broken">{en.r3.broken}</span><span className="late">{en.r3.late}</span></div>
    {children}
  </>;
}
