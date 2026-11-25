// NodeGraph (docs/designs/kyubi-ui-components.md): boxes top-down by what holds or defines
// them, joined by thin lines whose dash says the relation. The data says what is drawn; the
// layout is a tidy tree (each parent centred over its children), so the same data always
// draws the same picture.
import type { KeyboardEvent } from 'react';

/** How a box relates to its parent, or what another line says. */
export type EdgeKind = 'isa' | 'part' | 'link';

export interface GraphBox {
  readonly id: string;
  /** The small line above the title ("Kind · 2 machines", "Area"). */
  readonly caption: string;
  readonly title: string;
  /** A third line, when there is one ("3 signals"). */
  readonly sub?: string | undefined;
  /** The box it hangs under; null (or a box not in the graph) for the top. */
  readonly parent: string | null;
  /** How it relates to that parent. */
  readonly edge: EdgeKind;
  /** Nothing behind it yet (a kind no machine is): a dashed outline. */
  readonly empty?: boolean | undefined;
  /** It breaks a rule of the ontology (`warn`: only draft rules), said in words for a reader. */
  readonly breaks?: Breaks | undefined;
}

/** A rule broken: `alarm` for a confirmed rule, `warn` when every rule broken is a draft. */
export interface Breaks { readonly tone: 'alarm' | 'warn'; readonly words: string }

export interface GraphEdge {
  readonly from: string;
  readonly to: string;
  readonly kind: EdgeKind;
  /** The relation's words, drawn on the line. */
  readonly words?: string | undefined;
  /** The line breaks a rule of the ontology. */
  readonly breaks?: Breaks['tone'] | undefined;
}

const W = 160;
const H = 40;
const H_SUB = 55;
const GAP_X = 24;
const GAP_Y = 40;
const ROW = H_SUB + GAP_Y;
const PAD = 2;
const TITLE_CHARS = 22;
const HALF = 2;
const TEXT_X = 12;
const CAPTION_Y = 15;
const TITLE_Y = 32;
const SUB_Y = 48;
const WORD_CHAR = 6;
const WORD_PAD = 12;
const WORD_H = 16;
const WORD_BASE = 4;
const RADIUS = 3;
/** Where on a box's bottom edge a line along its row leaves, as a share of its width. */
const SIDE = 0.75;

const dash: Record<EdgeKind, string | undefined> = { isa: '1 3', part: undefined, link: '6 3' };

interface Placed { readonly box: GraphBox; readonly x: number; readonly y: number; readonly h: number }

/** Where each box goes: parents above, each centred over what hangs under it. */
export function layout(boxes: readonly GraphBox[]): { readonly placed: readonly Placed[]; readonly width: number; readonly height: number } {
  const ids = new Set(boxes.map((b) => b.id));
  const under = new Map<string | null, GraphBox[]>();
  for (const box of boxes) {
    const parent = box.parent !== null && ids.has(box.parent) && box.parent !== box.id ? box.parent : null;
    under.set(parent, [...(under.get(parent) ?? []), box]);
  }
  const widths = new Map<string, number>();
  const seen = new Set<string>();
  const width = (box: GraphBox): number => {
    const known = widths.get(box.id);
    if (known !== undefined) { return known; }
    if (seen.has(box.id)) { return W; }
    seen.add(box.id);
    const kids = under.get(box.id) ?? [];
    const sum = kids.reduce((total, kid) => total + width(kid), 0) + GAP_X * Math.max(0, kids.length - 1);
    const w = Math.max(W, sum);
    widths.set(box.id, w);
    return w;
  };
  const placed: Placed[] = [];
  const drawn = new Set<string>();
  let depthMax = 0;
  const place = (box: GraphBox, left: number, depth: number) => {
    if (drawn.has(box.id)) { return; }
    drawn.add(box.id);
    depthMax = Math.max(depthMax, depth);
    const w = width(box);
    placed.push({ box, x: left + (w - W) / HALF, y: depth * ROW, h: box.sub === undefined ? H : H_SUB });
    const kids = under.get(box.id) ?? [];
    let at = left + (w - kids.reduce((t, k) => t + width(k), 0) - GAP_X * Math.max(0, kids.length - 1)) / HALF;
    for (const kid of kids) {
      place(kid, at, depth + 1);
      at += width(kid) + GAP_X;
    }
  };
  let left = 0;
  for (const root of under.get(null) ?? []) {
    place(root, left, 0);
    left += width(root) + GAP_X;
  }
  // A box only reachable through a loop of parents: drawn at the top, never lost.
  for (const box of boxes) {
    if (!drawn.has(box.id)) {
      place(box, left, 0);
      left += W + GAP_X;
    }
  }
  return { placed, width: Math.max(W, left - GAP_X) + PAD * HALF, height: (depthMax + 1) * ROW - GAP_Y + PAD * HALF };
}

const short = (text: string) => (text.length > TITLE_CHARS ? `${text.slice(0, TITLE_CHARS - 1)}…` : text);

export function NodeGraph({ label, boxes, edges, selected, onSelect }: {
  readonly label: string;
  readonly boxes: readonly GraphBox[];
  readonly edges: readonly GraphEdge[];
  readonly selected: string | null;
  readonly onSelect: (id: string) => void;
}) {
  const { placed, width, height: laid } = layout(boxes);
  const at = new Map(placed.map((p) => [p.box.id, p]));
  const lines: { key: string; d: string; kind: EdgeKind; words?: string | undefined; breaks?: Breaks['tone'] | undefined; mx: number; my: number }[] = [];
  for (const p of placed) {
    const parent = p.box.parent === null ? undefined : at.get(p.box.parent);
    if (parent === undefined || parent.box.id === p.box.id) { continue; }
    const px = PAD + parent.x + W / HALF;
    const cx = PAD + p.x + W / HALF;
    const mid = PAD + p.y - GAP_Y / HALF;
    lines.push({ key: `${parent.box.id}>${p.box.id}`, d: `M${String(px)} ${String(PAD + parent.y + parent.h)}V${String(mid)}H${String(cx)}V${String(PAD + p.y)}`, kind: p.box.edge, mx: cx, my: mid });
  }
  for (const e of edges) {
    const a = at.get(e.from);
    const b = at.get(e.to);
    if (a === undefined || b === undefined || a === b) { continue; }
    const leftToRight = a.x <= b.x;
    const key = `${e.from}~${e.kind}~${e.to}`;
    if (a.y === b.y) {
      // Two boxes on one row: the line runs under the row, clear of the boxes between them and
      // of the lines down to their children, with room for its words.
      const ax = PAD + a.x + W * (leftToRight ? SIDE : 1 - SIDE);
      const bx = PAD + b.x + W * (leftToRight ? 1 - SIDE : SIDE);
      const under = PAD + a.y + H_SUB + WORD_H / HALF;
      lines.push({ key, d: `M${String(ax)} ${String(PAD + a.y + a.h)}V${String(under)}H${String(bx)}V${String(PAD + b.y + b.h)}`, kind: e.kind, words: e.words, breaks: e.breaks, mx: (ax + bx) / HALF, my: under });
      continue;
    }
    const ax = PAD + a.x + (leftToRight ? W : 0);
    const bx = PAD + b.x + (leftToRight ? 0 : W);
    const ay = PAD + a.y + a.h / HALF;
    const by = PAD + b.y + b.h / HALF;
    const d = `M${String(ax)} ${String(ay)}C${String((ax + bx) / HALF)} ${String(ay)} ${String((ax + bx) / HALF)} ${String(by)} ${String(bx)} ${String(by)}`;
    lines.push({ key, d, kind: e.kind, words: e.words, breaks: e.breaks, mx: (ax + bx) / HALF, my: (ay + by) / HALF });
  }
  // Tall enough for the lines that run under the last row, and their words.
  const height = Math.max(laid, ...lines.map((l) => l.my + WORD_H / HALF + PAD));
  const press = (id: string) => (event: KeyboardEvent) => {
    if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); onSelect(id); }
  };
  return (
    <div className="node-graph">
      <svg viewBox={`0 0 ${String(width)} ${String(height)}`} width={width} height={height} role="group" aria-label={label}>
        {lines.map((l) => <path key={l.key} className={`ng-edge ng-${l.kind}${l.breaks === undefined ? '' : ` ng-${l.breaks}`}`} d={l.d} strokeDasharray={dash[l.kind]} />)}
        {lines.filter((l) => l.words !== undefined).map((l) => {
          const words = l.words ?? '';
          const w = words.length * WORD_CHAR + WORD_PAD;
          return <g key={`${l.key}-words`} className={`ng-words${l.breaks === undefined ? '' : ` ng-${l.breaks}`}`}><rect x={l.mx - w / HALF} y={l.my - WORD_H / HALF} width={w} height={WORD_H} /><text x={l.mx} y={l.my + WORD_BASE} textAnchor="middle">{words}</text></g>;
        })}
        {placed.map((p) => {
          const on = p.box.id === selected;
          return (
            <g key={p.box.id} className={`ng-box${on ? ' ng-sel' : ''}${p.box.empty === true ? ' ng-empty' : ''}${p.box.breaks === undefined ? '' : ` ng-${p.box.breaks.tone}`}`} role="button" tabIndex={0} aria-pressed={on} aria-label={`${p.box.caption} ${p.box.title}${p.box.sub === undefined ? '' : `, ${p.box.sub}`}${p.box.breaks === undefined ? '' : `, ${p.box.breaks.words}`}`} onClick={() => { onSelect(p.box.id); }} onKeyDown={press(p.box.id)}>
              <title>{p.box.title}</title>
              <rect x={PAD + p.x} y={PAD + p.y} width={W} height={p.h} rx={RADIUS} />
              <text className="ng-caption" x={PAD + p.x + TEXT_X} y={PAD + p.y + CAPTION_Y}>{p.box.caption}</text>
              <text x={PAD + p.x + TEXT_X} y={PAD + p.y + TITLE_Y}>{short(p.box.title)}</text>
              {p.box.sub === undefined ? null : <text className="ng-caption" x={PAD + p.x + TEXT_X} y={PAD + p.y + SUB_Y}>{p.box.sub}</text>}
            </g>
          );
        })}
      </svg>
    </div>
  );
}

/** The dashes and what each says, above the graph. */
export function GraphLegend({ items }: { readonly items: readonly (readonly [EdgeKind | Breaks['tone'], string])[] }) {
  return (
    <div className="ng-legend">
      {items.map(([kind, words]) => <span key={`${kind}-${words}`} className={kind === 'alarm' || kind === 'warn' ? `ng-${kind}` : undefined}><svg viewBox="0 0 28 8" aria-hidden="true"><path d="M0 4h28" strokeDasharray={kind === 'alarm' || kind === 'warn' ? undefined : dash[kind]} /></svg>{words}</span>)}
    </div>
  );
}
