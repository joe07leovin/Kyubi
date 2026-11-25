import { fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import contract from '../../api/contract.json';
import { decode, modelGraphView, ontologyView } from '../../api/decode';
import type { ModelGraphView, OntologyView } from '../../api/types';
import { layout } from '../../components/NodeGraph';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok } from '../../test/fakeEngine';
import { Ontology } from './Ontology';
import { definitionsGraph, plantGraph } from './ontologyGraph';

const t = en.model.onto;
const node = (id: string, label: string, level: string, kind: string | null) => ({ id, label, level, class: kind, children: 0, measures: 0 });
// EXAMPLE words, as a pack would bring them: nothing here is a list the screen holds.
const ontology: OntologyView = {
  ...decode(ontologyView, contract.ontology),
  kinds: [
    { kind: 'equipment', description: '', is_a: null, parts: [], rules: [], part_rules: [], relation_rules: [], machines: [], machines_not_shown: 0 },
    { kind: 'rotating equipment', description: '', is_a: 'equipment', parts: [], rules: [], part_rules: [], relation_rules: [], machines: [], machines_not_shown: 0 },
    {
      kind: 'variable-speed drive', description: 'Drives a motor at a set speed.', is_a: 'rotating equipment', parts: ['motor', 'inverter'],
      rules: [
        { effect: 'must', measures: [{ measure: 'output frequency', unit: 'Hz' }], sentence: 'variable-speed drive must have output frequency', kind: 'variable-speed drive' },
        { effect: 'can', measures: [{ measure: 'motor current', unit: 'A' }], sentence: 'variable-speed drive can have motor current', kind: 'variable-speed drive' },
        { effect: 'must_not', measures: [{ measure: 'flow', unit: 'm³/h' }], sentence: 'rotating equipment must not have flow', kind: 'rotating equipment' },
      ],
      part_rules: [
        { effect: 'must', part: 'motor', sentence: 'variable-speed drive has part motor', kind: 'variable-speed drive', source: 'company.toml', draft: false },
        { effect: 'must_not', part: 'inverter', sentence: 'rotating equipment must not have inverter', kind: 'rotating equipment', source: 'ont-001.toml', draft: true },
      ],
      relation_rules: [{ effect: 'must', relation: 'feeds', word: 'feeds', target: 'motor', sentence: 'variable-speed drive must feeds motor', kind: 'variable-speed drive', source: 'company.toml', draft: false }],
      machines: [node('n7', 'VSD-1', 'equipment', 'variable-speed drive')], machines_not_shown: 1,
    },
    { kind: 'motor', description: '', is_a: 'rotating equipment', parts: [], rules: [], part_rules: [], relation_rules: [], machines: [], machines_not_shown: 0 },
  ],
};
const tank = node('k', 'Tank 2', 'equipment', 'tank');
const pump = node('p', 'P-101', 'equipment', 'pump');
const graph: ModelGraphView = {
  nodes: [
    { node: node('a', 'Packing 2', 'area', null), parent: null, signals: 0, violations: [] },
    { node: pump, parent: 'a', signals: 3, violations: [] },
    { node: tank, parent: 'a', signals: 1, violations: [] },
  ],
  nodes_not_shown: 2,
  links: [{ from: 'p', relation: 'feeds', word: 'feeds', to: 'k' }],
  violations_total: 0,
};
// The same graph breaking two rules: a measure the tank must have, a relation the pump must not.
const broken: ModelGraphView = {
  ...graph,
  nodes: [
    { node: node('a', 'Packing 2', 'area', null), parent: null, signals: 0, violations: [] },
    { node: pump, parent: 'a', signals: 3, violations: [{ node: pump, breach: 'relation_forbidden', other: tank, what: 'feeds', rule: 'pump must not feeds tank', source: 'company.toml', draft: false }] },
    { node: tank, parent: 'a', signals: 1, violations: [{ node: tank, breach: 'missing_measure', other: null, what: 'level', rule: 'tank must have level', source: 'ont-001.toml', draft: true }] },
  ],
  violations_total: 2,
};

afterEach(() => { window.location.hash = ''; });

describe('Model › Ontology', () => {
  it('draws each kind under what it is a kind of, a part that is a kind by a line and one that is not under its kind', () => {
    const { boxes, edges } = definitionsGraph(ontology);
    expect(boxes.find((b) => b.id === 'variable-speed drive')?.parent).toBe('rotating equipment');
    expect(boxes.find((b) => b.id === 'variable-speed drive')?.caption).toBe(t.kind(2));
    expect(boxes.find((b) => b.id === 'equipment')?.empty).toBe(true);
    // "has part" once; the relation rule a typed line with its words; the inherited part rule is
    // drawn on the kind that declares it, not again here.
    expect(edges).toEqual([
      { from: 'variable-speed drive', to: 'motor', kind: 'part' },
      { from: 'variable-speed drive', to: 'motor', kind: 'link', words: t.ruleEdge('must', 'feeds') },
    ]);
    const inverter = boxes.find((b) => b.title === 'inverter');
    expect([inverter?.caption, inverter?.parent, inverter?.edge]).toEqual([t.part, 'variable-speed drive', 'part']);
    // A parent is always above what hangs under it, each box once.
    const { placed } = layout(boxes);
    const at = new Map(placed.map((p) => [p.box.id, p]));
    for (const p of placed) {
      const parent = p.box.parent === null ? undefined : at.get(p.box.parent);
      if (parent !== undefined) { expect(parent.y).toBeLessThan(p.y); }
    }
    expect(new Set(placed.map((p) => p.box.id)).size).toBe(boxes.length);
  });

  it('never loses a box to a loop of parents or a missing one', () => {
    const { placed } = layout([
      { id: 'a', caption: '', title: 'a', parent: 'b', edge: 'isa' },
      { id: 'b', caption: '', title: 'b', parent: 'a', edge: 'isa' },
      { id: 'c', caption: '', title: 'c', parent: 'gone', edge: 'isa' },
    ]);
    expect(placed.map((p) => p.box.id).sort()).toEqual(['a', 'b', 'c']);
  });

  it('shows a kind\'s rules with their units, where an inherited rule comes from, its machines and the pack', async () => {
    window.location.hash = '#/model?tab=ontology';
    const { node: drawn } = engineFor({ 'look:ontology': ok(ontology) }, <Ontology />);
    const { container } = render(drawn);
    expect(await screen.findByText(t.selectKind)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: `${t.kind(2)} variable-speed drive` }));
    const panel = (await screen.findByText('Drives a motor at a set speed.')).closest('section') ?? document.body;
    expect(within(panel).getByText(t.effects.must)).toBeTruthy();
    expect(within(panel).getByText('output frequency')).toBeTruthy();
    expect(within(panel).getByText('Hz')).toBeTruthy();
    expect(within(panel).getByText(t.effects.must_not)).toBeTruthy();
    expect(within(panel).getAllByText(t.from('rotating equipment')).length).toBeGreaterThan(0);
    // Parts and relations it must, can and must not have, each with its pack; a draft marked.
    expect(within(panel).getByText(t.relationRule('feeds', 'motor'))).toBeTruthy();
    expect(within(panel).getAllByText('inverter')).toHaveLength(2);
    expect(within(panel).getByText((_, e) => e?.tagName === 'SMALL' && e.textContent.includes(t.draft) && e.textContent.includes('ont-001.toml'))).toBeTruthy();
    expect(within(panel).getByRole('link', { name: 'VSD-1' }).getAttribute('href')).toBe('#/model?tab=plant&node=n7');
    expect(within(panel).getByText(t.more(1))).toBeTruthy();
    expect(within(panel).getByText(t.actsOnWords('feeds', 'fed by'))).toBeTruthy();
    // The pack the definitions come from (the contract sample's is not a draft).
    expect(within(panel).getByText(ontology.pack)).toBeTruthy();
    expect(window.location.hash).toContain('kind=variable-speed');
    expectAccessible(container);
  });

  it('draws the confirmed plant with its relations in the packs\' words, and the selected node beside it', async () => {
    const { boxes, edges, words } = plantGraph(graph);
    expect(boxes.map((b) => [b.title, b.caption, b.sub])).toEqual([['Packing 2', 'area', undefined], ['P-101', 'equipment · pump', t.signals(3)], ['Tank 2', 'equipment · tank', t.signals(1)]]);
    expect(edges).toEqual([{ from: 'p', to: 'k', kind: 'link', words: 'feeds' }]);
    expect(words).toEqual(['feeds']);
    window.location.hash = '#/model?tab=ontology&view=knowledge';
    const { node: drawn } = engineFor({ 'look:model_graph': ok(graph) }, <Ontology />);
    const { container } = render(drawn);
    expect(await screen.findByText(t.notDrawn(2))).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: `equipment · pump P-101, ${t.signals(3)}` }));
    expect(await screen.findByText('feeds Tank 2')).toBeTruthy();
    expect(screen.getByRole('link', { name: t.openInPlant }).getAttribute('href')).toBe('#/model?tab=plant&node=p');
    expectAccessible(container);
  });

  it('marks what breaks a rule of the ontology, with the rule and its pack, and sends the person to Decisions', async () => {
    const { boxes, edges } = plantGraph(broken);
    expect(boxes.find((b) => b.id === 'p')?.breaks).toEqual({ tone: 'alarm', words: en.breaks.count(1, 0) });
    expect(boxes.find((b) => b.id === 'k')?.breaks?.tone).toBe('warn');
    expect(boxes.find((b) => b.id === 'a')?.breaks).toBeUndefined();
    expect(edges[0]?.breaks).toBe('alarm');
    window.location.hash = '#/model?tab=ontology&view=knowledge&node=p';
    const { node: drawn } = engineFor({ 'look:model_graph': ok(broken) }, <Ontology />);
    const { container } = render(drawn);
    expect(await screen.findByText(t.broken(2))).toBeTruthy();
    expect(screen.getByRole('button', { name: `equipment · pump P-101, ${t.signals(3)}, ${en.breaks.count(1, 0)}` })).toBeTruthy();
    expect(screen.getByText(en.breaks.line('relation_forbidden', 'P-101', 'feeds', 'Tank 2'))).toBeTruthy();
    expect(screen.getByText(en.breaks.rule('pump must not feeds tank', 'company.toml'))).toBeTruthy();
    expect(screen.getAllByRole('link', { name: t.decide })[0]?.getAttribute('href')).toBe('#/decisions?filter=ontology');
    expect(container.querySelectorAll('.ng-box.ng-alarm')).toHaveLength(1);
    expect(container.querySelectorAll('.ng-edge.ng-alarm')).toHaveLength(1);
    expectAccessible(container);
  });

  it('opens the knowledge graph from its old address', async () => {
    window.location.hash = '#/model?tab=ontology&view=plant';
    const { node: drawn } = engineFor({ 'look:model_graph': ok(graph) }, <Ontology />);
    render(drawn);
    expect(await screen.findByText(t.notDrawn(2))).toBeTruthy();
  });

  it('says what is missing instead of an empty picture', async () => {
    const { node: drawn } = engineFor({ 'look:ontology': ok({ ...ontology, kinds: [] }) }, <Ontology />);
    render(drawn);
    expect(await screen.findByText(t.noDictionary)).toBeTruthy();
  });

  it('decodes the engine\'s samples', () => {
    expect(decode(modelGraphView, contract.model_graph).links[0]?.word).toBe('feeds');
  });
});
