// Model › Ontology (docs/designs/v27/types.html): the definitions the site's packs declare as a
// graph (is a, has part, the rules between kinds) with the selected kind's rules beside it, and
// the knowledge graph (the confirmed machines and the relations people confirmed) checked
// against them: what breaks a rule is red, with the rule and its pack. Every word is the packs';
// nothing is a list here.
import type { KindDefinitionView, KindEffect, ModelGraphView, OntologyView } from '../../api/types';
import { definitionsGraph, plantGraph } from './ontologyGraph';
import { useUrlState } from '../../app/url';
import { usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { DetailList } from '../../components/DetailList';
import { EmptyState } from '../../components/EmptyState';
import { GraphLegend, NodeGraph } from '../../components/NodeGraph';
import { Panel } from '../../components/Panel';
import { RuleBreaks } from '../../components/RuleBreaks';
import { Truncate } from '../../components/Truncate';
import { ViewTabs } from '../../components/ViewTabs';
import { en } from '../../strings/en';

const t = en.model.onto;
type View = 'definitions' | 'knowledge';

export function Ontology() {
  const [asked, setView] = useUrlState('view', 'definitions');
  // "plant" is the address this view had before it was named the knowledge graph.
  const view: View = asked === 'knowledge' || asked === 'plant' ? 'knowledge' : 'definitions';
  return <div className="column">
    <ViewTabs<View> label={t.viewsLabel} tabs={[{ id: 'definitions', label: t.views.definitions }, { id: 'knowledge', label: t.views.knowledge }]} selected={view} onSelect={setView} />
    {view === 'knowledge' ? <KnowledgeGraph /> : <Definitions />}
  </div>;
}

function Definitions() {
  const [state] = usePoll((client, signal) => client.ontology(signal), 'ontology');
  const [selected, select] = useUrlState('kind');
  return <Show state={state}>{(view) => {
    if (view.kinds.length === 0) { return <EmptyState text={t.noDictionary} />; }
    const { boxes, edges } = definitionsGraph(view);
    const chosen = view.kinds.find((k) => k.kind === selected) ?? null;
    return <div className="ontology-split">
      <div>
        <GraphLegend items={[['isa', t.isA], ['part', t.hasPart], ...(edges.some((e) => e.kind === 'link') ? [['link', t.betweenKinds] as const] : [])]} />
        <NodeGraph label={t.definitionsGraph} boxes={boxes} edges={edges} selected={chosen?.kind ?? null} onSelect={(id) => { if (view.kinds.some((k) => k.kind === id)) { select(id); } }} />
        {view.kinds_not_shown > 0 ? <p className="help">{t.notDrawn(view.kinds_not_shown)}</p> : null}
      </div>
      <Definition view={view} kind={chosen} />
    </div>;
  }}</Show>;
}

function Definition({ view, kind }: { readonly view: OntologyView; readonly kind: KindDefinitionView | null }) {
  const pack = <DetailList rows={[{ label: t.pack, value: view.draft ? `${view.pack} · ${t.draft}` : view.pack }]} />;
  const actsOn = <>
    <h4 className="caption">{t.actsOn}</h4>
    {view.acts_on.length === 0 ? <p className="help">{t.actsOnNone}</p> : <ul className="plain">{view.acts_on.map((k) => <li key={k.id}>{t.actsOnWords(k.forward, k.back)}</li>)}</ul>}
  </>;
  if (kind === null) {
    return <Panel title={t.definition}><div className="panel-body"><p className="help">{t.selectKind}</p>{actsOn}{pack}</div></Panel>;
  }
  const effects: readonly KindEffect[] = ['must', 'usual', 'can', 'must_not'];
  const loose = kind.parts.filter((part) => !kind.part_rules.some((r) => r.effect === 'must' && r.part === part));
  return <Panel title={t.definition} sub={kind.kind}><div className="panel-body">
    {kind.description === '' ? null : <p>{kind.description}</p>}
    <DetailList rows={[
      ...(kind.is_a === null ? [] : [{ label: t.isA, value: kind.is_a }]),
      // A part it must have is listed once, under Must have.
      ...(loose.length === 0 ? [] : [{ label: t.hasPart, value: loose.join(', ') }]),
    ]} />
    {effects.map((effect) => {
      const rules = kind.rules.filter((r) => r.effect === effect);
      const parts = kind.part_rules.filter((r) => r.effect === effect);
      const relations = kind.relation_rules.filter((r) => r.effect === effect);
      if (effect === 'usual' && rules.length + parts.length + relations.length === 0) { return null; }
      // Where an inherited rule comes from, and a draft rule (it only warns) marked.
      const origin = (declared: string, draft: boolean, source: string) => <small className="help">{[declared === kind.kind ? '' : t.from(declared), draft ? t.draft : '', source].filter((x) => x !== '').join(' · ')}</small>;
      return <section key={effect}>
        <h4 className="caption">{t.effects[effect]}</h4>
        {rules.length + parts.length + relations.length === 0 ? <p className="help">{t.none}</p> : <ul className="plain facts-list">
          {rules.map((rule) => <li key={rule.sentence} className="version-row" title={rule.sentence}>
            <span>{rule.measures.map((m) => m.measure).join(' or ')}{rule.kind === kind.kind ? null : <small className="help"> {t.from(rule.kind)}</small>}</span>
            <span className="mono">{rule.measures.map((m) => m.unit).filter((u) => u !== '').join(' · ')}</span>
          </li>)}
          {parts.map((rule) => <li key={rule.sentence} className="version-row" title={rule.sentence}>
            <span>{t.partRule(rule.part)}{origin(rule.kind, rule.draft, rule.source)}</span>
            <span className="help">{t.partWord}</span>
          </li>)}
          {relations.map((rule) => <li key={rule.sentence} className="version-row" title={rule.sentence}>
            <span>{t.relationRule(rule.word, rule.target)}{origin(rule.kind, rule.draft, rule.source)}</span>
            <span className="help">{t.relationWord}</span>
          </li>)}
        </ul>}
      </section>;
    })}
    <h4 className="caption">{t.machines}</h4>
    {kind.machines.length === 0 ? <p className="help">{t.noMachines}</p> : <ul className="plain">
      {kind.machines.map((m) => <li key={m.id}><a href={`#/model?tab=plant&node=${encodeURIComponent(m.id)}`}><Truncate text={m.label} /></a></li>)}
      {kind.machines_not_shown > 0 ? <li className="help">{t.more(kind.machines_not_shown)}</li> : null}
    </ul>}
    {actsOn}
    {pack}
  </div></Panel>;
}

function KnowledgeGraph() {
  const [state] = usePoll((client, signal) => client.modelGraph(signal), 'model_graph');
  const [selected, select] = useUrlState('node');
  return <Show state={state}>{(view) => {
    if (view.nodes.length === 0) { return <EmptyState text={t.noModel} />; }
    const { boxes, edges, words } = plantGraph(view);
    return <div className="ontology-split">
      <div>
        {view.violations_total === 0 ? null : <p className="help"><span className="rule-break">{t.broken(view.violations_total)}</span> <a href="#/decisions?filter=ontology">{t.decide}</a></p>}
        <GraphLegend items={[['part', t.partOf], ...words.map((w) => ['link', w] as const), ...(boxes.some((b) => b.breaks?.tone === 'alarm') ? [['alarm', t.breaksLegend] as const] : []), ...(boxes.some((b) => b.breaks?.tone === 'warn') ? [['warn', t.warnsLegend] as const] : [])]} />
        <NodeGraph label={t.plantGraph} boxes={boxes} edges={edges} selected={selected === '' ? null : selected} onSelect={select} />
        {view.nodes_not_shown > 0 ? <p className="help">{t.notDrawn(view.nodes_not_shown)}</p> : null}
      </div>
      <Node view={view} id={selected} />
    </div>;
  }}</Show>;
}

function Node({ view, id }: { readonly view: ModelGraphView; readonly id: string }) {
  const node = view.nodes.find((n) => n.node.id === id) ?? null;
  if (node === null) { return <Panel title={t.views.knowledge}><div className="panel-body"><p className="help">{t.selectNode}</p></div></Panel>; }
  const name = (other: string) => view.nodes.find((n) => n.node.id === other)?.node.label ?? other;
  const held = view.nodes.filter((n) => n.parent === id);
  const relations = [
    ...view.links.filter((l) => l.from === id).map((l) => `${l.word} ${name(l.to)}`),
    ...view.links.filter((l) => l.to === id).map((l) => `${name(l.from)} ${l.word}`),
  ];
  return <Panel title={node.node.label} sub={node.node.level ?? undefined} actions={<a href={`#/model?tab=plant&node=${encodeURIComponent(id)}`}>{t.openInPlant}</a>}><div className="panel-body">
    <DetailList rows={[
      { label: t.kindOf, value: node.node.class ?? t.noKind },
      { label: t.partOf, value: node.parent === null ? t.top : name(node.parent) },
      { label: t.holds, value: held.length === 0 ? t.signals(node.signals) : `${held.map((h) => h.node.label).join(', ')} · ${t.signals(node.signals)}` },
    ]} />
    <h4 className="caption">{t.relations}</h4>
    {relations.length === 0 ? <p className="help">{t.noRelations}</p> : <ul className="plain">{relations.map((r) => <li key={r}>{r}</li>)}</ul>}
    {node.violations.length === 0 ? null : <>
      <h4 className="caption">{t.breaks}</h4>
      <RuleBreaks items={node.violations} />
      <a href="#/decisions?filter=ontology">{t.decide}</a>
    </>}
  </div></Panel>;
}
