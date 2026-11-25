// What Model › Ontology draws, from the engine's two looks: no kind, measure or relation word is
// written here; they all come from the packs through the looks.
import type { ModelGraphView, OntologyView } from '../../api/types';
import type { GraphBox, GraphEdge } from '../../components/NodeGraph';
import { en } from '../../strings/en';

const t = en.model.onto;

/** The kinds, each under the kind it is a kind of; a part the dictionary does not define as a
 * kind hangs under the kind that has it; a part that is a kind itself is joined by a line. */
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
  }
  return { boxes, edges };
}

/** The confirmed model: each node under what holds it, with its signals; the relations people
 * confirmed drawn with their words (and each word once in the legend). */
export function plantGraph(view: ModelGraphView): { readonly boxes: readonly GraphBox[]; readonly edges: readonly GraphEdge[]; readonly words: readonly string[] } {
  const boxes: GraphBox[] = view.nodes.map((n) => ({
    id: n.node.id,
    caption: [n.node.level, n.node.class].filter((x): x is string => x !== null && x !== '').join(' · '),
    title: n.node.label,
    sub: n.signals === 0 ? undefined : t.signals(n.signals),
    parent: n.parent,
    edge: 'part',
  }));
  const edges: GraphEdge[] = view.links.map((l) => ({ from: l.from, to: l.to, kind: 'link', words: l.word }));
  return { boxes, edges, words: [...new Set(view.links.map((l) => l.word))] };
}
