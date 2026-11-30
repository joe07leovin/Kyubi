import { Selectable } from './Selectable';
import { StatusBadge } from './StatusBadge';
import { Truncate } from './Truncate';
import { Stack } from './Stack';
import { useId, useRef, type ReactNode } from 'react';
import { en } from '../strings/en';
import { AdapterIcon } from './AdapterIcon';
import { useBoxes } from './useBoxes';

/** flowing: readings arrive or leave; stale: late; down: stopped or failing; held: cannot start
 * until its cause is fixed (it says why); off: switched off on purpose. */
export type EndState = 'flowing' | 'stale' | 'down' | 'held' | 'off' | 'unknown';

/** One adapter at the edge of the site: its own box, its own arrow, its own state. */
export interface FlowEnd {
  readonly id: string;
  readonly name: string;
  /** What it speaks, small beside the name. */
  readonly kind: string;
  readonly icon?: readonly string[] | null | undefined;
  readonly state: EndState;
  readonly note: string;
  readonly at?: number | null;
  readonly now?: number;
}

export interface FlowSide {
  readonly title: string;
  /** How the side is doing as a whole, at the right of its title. */
  readonly summary: string;
  readonly ends: readonly FlowEnd[];
  /** Said when the side has no box yet. */
  readonly empty: string;
  /** Adding one more, a plain link under the boxes; `primary` marks the screen's one action. */
  readonly add: { readonly label: string; readonly href: string; readonly primary?: boolean | undefined };
}

const marks = { flowing: 'ok', stale: 'warn', down: 'fault', held: 'fault', off: 'none', unknown: 'none' } as const;
// Wires leave each box at its middle and land spread over the hub's height, a lane apart, so
// no two wires share a line (v27: one arrow per adapter, never a shared bus).
const HALF = 2;
const LANE = 6;
const INSET = 24;
const ARROW = 8;
const CROSS = 4;

/**
 * Sources in boxes at the left, each with its own arrow into Kyubi in the middle; outputs in
 * boxes at the right, each with its own arrow out. An arrow is solid while flowing, gilt and
 * dashed when stale, red and dashed with a cross when down. Picking a box selects it.
 */
export function SiteFlow({ inbound, outbound, hub, selected, onSelect }: {
  readonly inbound: FlowSide;
  readonly outbound: FlowSide;
  readonly hub: ReactNode;
  readonly selected: string;
  readonly onSelect: (id: string) => void;
}) {
  const root = useRef<HTMLDivElement>(null);
  const arrow = `end${useId().replace(/:/g, '')}`;
  const boxes = useBoxes(root, 'flow-box', [inbound, outbound]);
  const centre = boxes.get('hub');
  const wires = centre === undefined ? [] : [...wiresOf(inbound.ends, 'in'), ...wiresOf(outbound.ends, 'out')];
  function wiresOf(ends: readonly FlowEnd[], side: 'in' | 'out') {
    if (centre === undefined) { return []; }
    const top = centre.top + INSET;
    const span = Math.max(centre.bottom - centre.top - INSET * HALF, 0);
    return ends.flatMap((end, at) => {
      const box = boxes.get(end.id);
      if (box === undefined) { return []; }
      const y1 = (box.top + box.bottom) / HALF;
      const y2 = ends.length === 1 ? (centre.top + centre.bottom) / HALF : top + (span * at) / (ends.length - 1);
      const into = side === 'in';
      const x1 = into ? box.right : centre.right;
      const x2 = into ? centre.left : box.left;
      const lane = into ? x1 + INSET + at * LANE : x2 - INSET - at * LANE;
      const path = into ? `M ${String(x1)} ${String(y1)} H ${String(lane)} V ${String(y2)} H ${String(x2)}` : `M ${String(x1)} ${String(y2)} H ${String(lane)} V ${String(y1)} H ${String(x2)}`;
      const cross = into ? { x: x2 - ARROW * HALF, y: y2 } : { x: x2 - ARROW * HALF, y: y1 };
      return [{ id: `${side}:${end.id}`, state: end.state, path, cross }];
    });
  }
  const side = (part: FlowSide, where: 'in' | 'out') => (
    <section className={`flow-side flow-${where}`} aria-label={part.title}>
      <div className="flow-side-head"><span>{part.title}</span><span>{part.summary}</span></div>
      <EndList ends={part.ends} empty={part.empty} selected={selected} onSelect={(id) => {
        onSelect(id);
        const card = root.current?.querySelector(`[data-flow-box="${CSS.escape(id)}"]`);
        if (typeof card?.scrollIntoView === 'function') { card.scrollIntoView({ block: 'nearest', inline: 'nearest' }); }
      }} />
      <a className={part.add.primary === true ? 'btn flow-add' : 'flow-add'} data-primary={part.add.primary === true ? true : undefined} href={part.add.href}>{part.add.label}</a>
    </section>
  );
  return (
    <div className="site-flow" ref={root}>
      <svg className="flow-wires" aria-hidden="true">
        <defs>
          {(['flowing', 'stale', 'down', 'held', 'off', 'unknown'] as const).map((state) => <marker key={state} id={`${arrow}-${state}`} className={`end-arrow end-arrow-${state}`} viewBox="0 0 8 8" refX="8" refY="4" markerWidth="8" markerHeight="8" markerUnits="userSpaceOnUse" orient="auto"><path d="M 0 1 L 7 4 L 0 7" /></marker>)}
        </defs>
        {wires.map((wire) => (
          <g key={wire.id} className={`end-wire end-wire-${wire.state}`}>
            <path d={wire.path} markerEnd={`url(#${arrow}-${wire.state})`} />
            {wire.state === 'down' ? <path className="end-cross" d={`M ${String(wire.cross.x - CROSS)} ${String(wire.cross.y - CROSS)} l ${String(CROSS * HALF)} ${String(CROSS * HALF)} m 0 ${String(-CROSS * HALF)} l ${String(-CROSS * HALF)} ${String(CROSS * HALF)}`} /> : null}
          </g>
        ))}
      </svg>
      {side(inbound, 'in')}
      <div className="flow-hub" data-flow-box="hub">{hub}</div>
      {side(outbound, 'out')}
      <ul className="sr-only" aria-label={en.site.links}>
        {inbound.ends.map((end) => <li key={`in:${end.id}`}>{en.site.link(end.name, en.site.kyubi, en.site.states[end.state])}</li>)}
        {outbound.ends.map((end) => <li key={`out:${end.id}`}>{en.site.link(en.site.kyubi, end.name, en.site.states[end.state])}</li>)}
      </ul>
    </div>
  );
}

/**
 * Adapter boxes one under the other, each with its icon, name, what it speaks, a short note and
 * its state mark; the same box in the flow and in the In and Out lists. Picking one selects it.
 */
export function EndList({ ends, empty, selected, onSelect }: { readonly ends: readonly FlowEnd[]; readonly empty: string; readonly selected: string; readonly onSelect: (id: string) => void }) {
  if (ends.length === 0) {
    return <p className="help">{empty}</p>;
  }
  return <Stack className="flow-ends">
    {ends.map((end) => (
      <Selectable key={end.id} className="flow-end" data-flow-box={end.id} data-state={end.state} state={end.state === 'down' || end.state === 'held' ? 'failing' : end.state === 'stale' ? 'stale' : 'ok'} selected={selected === end.id} onSelect={() => { onSelect(end.id); }}>
        <AdapterIcon paths={end.icon} />
        <span className="flow-end-name"><Truncate text={end.name} /><small><Truncate text={end.kind} /></small></span>
        <span className="flow-end-state">
          <StatusBadge tone={marks[end.state]} label={end.state === 'down' ? en.site.stopped : en.site.states[end.state]} />
          {end.at === null || end.at === undefined || end.now === undefined
            ? <span className="flow-end-note"><Truncate text={end.note} /></span>
            : <time className="flow-end-note" dateTime={new Date(end.at).toISOString()} title={new Date(end.at).toLocaleString()}>{en.site.shortAge(end.now - end.at)}</time>}
        </span>
      </Selectable>
    ))}
  </Stack>;
}
