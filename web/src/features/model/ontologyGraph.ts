// What Model › Ontology draws, from the engine's two looks: no kind, measure or relation word is
// written here; they all come from the packs through the looks.
import type { ModelGraphView, OntologyView, ViolationView } from '../../api/types';
import type { Breaks, GraphBox, GraphEdge } from '../../components/NodeGraph';
import { en } from '../../strings/en';

const t = en.model.onto;

/** The kinds, each under the kind it is a kind of; a part the dictionary does not define as a
 * kind hangs under the kind that has it; a part that is a kind itself is joined by a line. The
 * rules between kinds (can or must not have a part, must, can or must not have a relation to a
 * kind) are lines with their words, drawn once on the kind that declares them. */
export function definitionsGraph(view: OntologyView): { readonly boxes: readonly GraphBox[]; readonly edges: readonly GraphEdge[] } {
  const kinds = new Set(view.kinds.map((k) => k.kind));
  const boxes: GraphBox[] = view.kinds.map((k) => ({
    id: k.kind,
    caption: t.kind(k.machines.length + k.machines_not_shown),
    title: k.kind,
    parent: k.is_a,
    edge: 'isa',
    empty: k.machines.length === 0,
  }));
  const edges: GraphEdge[] = [];
  for (const k of view.kinds) {
    for (const part of k.parts) {
      if (kinds.has(part)) {
        edges.push({ from: k.kind, to: part, kind: 'part' });
      } else {
        boxes.push({ id: `${k.kind}\u0000${part}`, caption: t.part, title: part, parent: k.kind, edge: 'part', empty: true });
      }
    }
    for (const r of k.part_rules) {
      // "has part" is drawn above; the other part rules only between two kinds.
      if (r.kind !== k.kind || !kinds.has(r.part) || (r.effect === 'must' && k.parts.includes(r.part))) { continue; }
      edges.push({ from: k.kind, to: r.part, kind: 'part', words: t.partEdge[r.effect] });
    }
    for (const r of k.relation_rules) {
      if (r.kind !== k.kind || !kinds.has(r.target)) { continue; }
      edges.push({ from: k.kind, to: r.target, kind: 'link', words: t.ruleEdge(r.effect, r.word) });
    }
  }
  return { boxes, edges };
}

/** How a node or line stands against the ontology: alarm for a confirmed rule, warn when every
 * rule it breaks is a draft. */
function breaks(found: readonly ViolationView[]): Breaks | undefined {
  if (found.length === 0) { return undefined; }
  const drafts = found.filter((v) => v.draft).length;
  return { tone: drafts === found.length ? 'warn' : 'alarm', words: en.breaks.count(found.length, drafts) };
}

const RELATION_BREACHES: readonly string[] = ['relation_forbidden', 'relation_not_allowed'];

/** The knowledge graph: each node under what holds it, with its signals; the relations people
 * confirmed drawn with their words (and each word once in the legend); a node or relation that
 * breaks a rule of the ontology marked. */
export function plantGraph(view: ModelGraphView): { readonly boxes: readonly GraphBox[]; readonly edges: readonly GraphEdge[]; readonly words: readonly string[] } {
  const boxes: GraphBox[] = view.nodes.map((n) => ({
    id: n.node.id,
    caption: [n.node.level, n.node.class].filter((x): x is string => x !== null && x !== '').join(' · '),
    title: n.node.label,
    sub: n.signals === 0 ? undefined : t.signals(n.signals),
    parent: n.parent,
    edge: 'part',
    breaks: breaks(n.violations),
  }));
  const all = view.nodes.flatMap((n) => n.violations);
  const edges: GraphEdge[] = view.links.map((l) => {
    const broken = all.filter((v) => RELATION_BREACHES.includes(v.breach) && v.node.id === l.from && v.other?.id === l.to && v.what === l.relation);
    return { from: l.from, to: l.to, kind: 'link', words: l.word, breaks: breaks(broken)?.tone };
  });
  return { boxes, edges, words: [...new Set(view.links.map((l) => l.word))] };
}
