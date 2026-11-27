// Model › a machine › Relationships (owner-approved docs/designs/relationships.html): the machine
// in the middle of what holds it, what it holds and what it feeds or is fed by; the same facts in
// words (the graph's text alternative); its kind's rules from the packs, each with the signal that
// answers it or Find it; and how a SQL output lays the model out. Every box is a button that
// opens that machine. Words come from the engine and its packs only.
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { useEngineChange, type Outcome, refusedText } from '../../app/change';
import { useEngine, usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import type { KindRuleView, LinkedNode, PlantNode, RelationshipsView } from '../../api/types';
import { queryKeys } from '../../api/queryKeys';
import { Button } from '../../components/Button';
import { tone } from '../../components/State';
import { Truncate } from '../../components/Truncate';
import { en } from '../../strings/en';

const t = en.model.rel;

/** Where each box sits in the drawing (percent of its width and height): the machine in the
 * middle, what holds it above, what it feeds right, what feeds it left, its parts and missing
 * must-haves below. */
const MIDDLE = 50;
const TOP = 14;
const ROW = 50;
const BOTTOM = 84;
const LEFT = 14;
const RIGHT = 86;
const PERCENT = 100;
const HALF = 2;

interface Box { readonly id: string; readonly label: string; readonly sub: string | null; readonly x: number; readonly y: number; readonly line: string; readonly node: PlantNode | null; readonly missing: boolean }

/** Spread `n` boxes evenly along a row. */
const spread = (n: number, at: number) => (PERCENT * (at + 1)) / (n + 1);

export function boxes(view: RelationshipsView): readonly Box[] {
  const holder = view.part_of[0];
  const missing = view.rules.filter((r) => r.effect === 'must' && r.found.length === 0);
  const below = [...view.has_part.map((n) => ({ node: n, missing: false, label: n.label, sub: n.class })), ...missing.map((r) => ({ node: null, missing: true, label: t.notFound(r.measures.join(t.or)), sub: null }))];
  return [
    ...(holder === undefined ? [] : [{ id: holder.id, label: holder.label, sub: null, x: MIDDLE, y: TOP, line: t.partOf, node: holder, missing: false }]),
    ...view.links_in.map((l, i) => ({ id: `in:${l.relation}:${l.node.id}`, label: l.node.label, sub: l.node.class, x: LEFT, y: ROW + (i * (BOTTOM - ROW)) / Math.max(1, view.links_in.length), line: l.word, node: l.node, missing: false })),
    ...view.links_out.map((l, i) => ({ id: `out:${l.relation}:${l.node.id}`, label: l.node.label, sub: l.node.class, x: RIGHT, y: ROW + (i * (BOTTOM - ROW)) / Math.max(1, view.links_out.length), line: l.word, node: l.node, missing: false })),
    ...below.map((b, i) => ({ id: b.node?.id ?? `missing:${b.label}`, label: b.label, sub: b.sub, x: spread(below.length, i), y: BOTTOM, line: b.missing ? t.mustHave : t.hasPart, node: b.node, missing: b.missing })),
  ];
}

export function Relationships({ machine, open }: { readonly machine: string; readonly open: (id: string) => void }) {
  const [state] = usePoll((client, signal) => client.relationships(machine, signal), `relationships:${machine}`);
  return <Show state={state}>{(view) => <Body view={view} open={open} />}</Show>;
}

function Body({ view, open }: { readonly view: RelationshipsView; readonly open: (id: string) => void }) {
  const kind = view.is_a[0] ?? null;
  return (
    <div className="relationships">
      {/* Flat canvas (design standard 2026-11-23): the diagram first, with the one exception a
          person can act on; the rest are sections on the canvas, apart by a rule. */}
      <section className="rel-section rel-around" aria-labelledby="rel-around">
        <h3 id="rel-around" className="plate-title"><Truncate text={t.around(view.machine.label)} /></h3>
        <Exception view={view} />
        <Graph view={view} open={open} />
        <p className="help">{t.legend}</p>
      </section>
      <div className="rel-side">
        <section className="rel-section" aria-labelledby="rel-words">
          <h3 id="rel-words" className="plate-title">{t.inWords}</h3>
          <dl className="facts rel-words">
            {kind === null ? null : <><dt>{t.isA}</dt><dd>{view.is_a.join(t.chain)} <span className="help">{t.fromSchema(view.schema)}</span></dd></>}
            {(view.broader?.length ?? 0) > 0 ? <><dt>{t.broader}</dt><dd>{view.broader?.join(t.and)}</dd></> : null}
            {(view.evidenced_kinds?.length ?? 0) > 0 ? <><dt>{t.evidencedKinds}</dt><dd>{view.evidenced_kinds?.join(t.and)}</dd></> : null}
            {view.part_of.length === 0 ? null : <><dt>{t.partOf}</dt><dd>{view.part_of.map((n, i) => <span key={n.id}>{i === 0 ? null : t.chain}<button type="button" className="linkish" onClick={() => { open(n.id); }}><Truncate text={n.label} /></button></span>)}</dd></>}
            {view.has_part.length === 0 ? null : <><dt>{t.hasPart}</dt><dd>{view.has_part.map((n, i) => <span key={n.id}>{i === 0 ? null : t.and}<button type="button" className="linkish" onClick={() => { open(n.id); }}><Truncate text={n.label} /></button></span>)}{view.has_part_not_shown > 0 ? <span className="help">{t.more(view.has_part_not_shown)}</span> : null}</dd></>}
            {[...byWord(view.links_out), ...byWord(view.links_in)].map(([word, nodes]) => <Linked key={word} word={word} nodes={nodes} open={open} />)}
          </dl>
          <RemoveLinks key={view.machine.id} view={view} />
        </section>
        {kind === null || view.rules.length === 0 ? null : (
          <section className="rel-section" aria-labelledby="rel-rules">
            <h3 id="rel-rules" className="plate-title">{t.shouldHave(kind)}</h3>
            <ul className="plain rel-rules">
              {view.rules.map((rule) => <Rule key={rule.sentence} rule={rule} machine={view.machine.label} />)}
            </ul>
            <p className="help">{t.fromSchema(view.schema)}</p>
          </section>
        )}
        {view.link_kinds.length === 0 ? null : <Propose view={view} />}
      </div>
      {view.tables.length === 0 ? null : (
        <details className="rel-section rel-db">
          <summary>{t.database}</summary>
          <pre className="rule-file rel-tables">{view.tables.map((table) => t.table(table.entity, table.columns.map((c) => { const to = table.references.find(([col]) => col === c); return to === undefined ? c : t.refers(c, to[1]); }))).join('\n')}</pre>
          {view.outputs.filter((o) => o.kind_views.length > 0).map((o) => <p key={o.id} className="help">{t.kindViews(o.id, o.kind_views.map(([, name]) => name))}</p>)}
          {view.outputs.length === 0 ? null : (() => {
            const mine = view.outputs.flatMap((o) => o.kind_views).find(([kind]) => kind === view.machine.class);
            return <p>{mine === undefined ? t.noKindView(view.machine.label) : t.inKindView(view.machine.label, mine[1])}</p>;
          })()}
          <p className="help">{t.databaseHelp}</p>
        </details>
      )}
    </div>
  );
}

/** The one exception a person can act on: the first must-have of the kind no signal answers,
 * with Find it. Nothing when every must-have is answered. */
function Exception({ view }: { readonly view: RelationshipsView }) {
  const missing = view.rules.find((r) => r.effect === 'must' && r.found.length === 0);
  if (missing === undefined) { return null; }
  return (
    <p className="rel-exception" {...tone('warn')}>
      <span className="rel-mark" aria-hidden="true">{t.marks.missing}</span>
      <span className="rel-exception-text"><Truncate text={t.exception(view.machine.label, missing.measures.join(t.or))} /></span>
      <a href={`#/site?tab=tags&q=${encodeURIComponent(view.machine.label)}`}>{t.findIt}</a>
    </p>
  );
}

/** Confirmed relations grouped by their words ("feeds", "fed by"), in the packs' order. */
function byWord(links: readonly LinkedNode[]): readonly (readonly [string, readonly PlantNode[]])[] {
  const words = new Map<string, PlantNode[]>();
  for (const l of links) { words.set(l.word, [...(words.get(l.word) ?? []), l.node]); }
  return [...words.entries()];
}

function Linked({ word, nodes, open }: { readonly word: string; readonly nodes: readonly PlantNode[]; readonly open: (id: string) => void }) {
  return <><dt>{word}</dt><dd>{nodes.map((n, i) => <span key={n.id}>{i === 0 ? null : t.and}<button type="button" className="linkish" onClick={() => { open(n.id); }}><Truncate text={n.label} /></button></span>)}</dd></>;
}

function RemoveLinks({ view }: { readonly view: RelationshipsView }) {
  const { client } = useEngine();
  const change = useEngineChange();
  const cache = useQueryClient();
  const [target, choose] = useState<{ from: string; relation: string; to: string; label: string } | null>(null);
  const [why, setWhy] = useState('');
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<Outcome | null>(null);
  const removal = (link: LinkedNode, incoming: boolean) => {
    const from = incoming ? link.node : view.machine;
    const to = incoming ? view.machine : link.node;
    const word = view.link_kinds.find((kind) => kind.id === link.relation)?.forward ?? link.word;
    return { from: from.id, relation: link.relation, to: to.id, label: `${from.label} ${word} ${to.label}` };
  };
  const links = [...view.links_out.map((link) => removal(link, false)), ...view.links_in.map((link) => removal(link, true))];
  return <>
    {links.length === 0 ? null : <ul className="plain stack stack-rows">{links.map((link) =>
      <li key={JSON.stringify([link.from, link.relation, link.to])}>
        <button className="linkish" type="button" disabled={busy} onClick={() => { choose(link); setWhy(''); setResult(null); }}>
          <Truncate text={t.removeLink(link.label)} />
        </button>
      </li>,
    )}</ul>}
    {target === null ? null : <form className="rel-ask" onSubmit={(event) => {
      event.preventDefault();
      const reason = why.trim();
      if (busy || reason === '') { return; }
      setBusy(true);
      setResult(null);
      const { from, relation, to } = target;
      void change(async () => {
        const { digest } = await client.linkProposals();
        const review = await client.reviewRelationship(digest, { operation: 'remove_relationship', from, relation, to, why: reason });
        return client.apply(review);
      }).then((outcome) => {
        setBusy(false);
        setResult(outcome);
        if (outcome.kind === 'done') { choose(null); setWhy(''); }
        void cache.invalidateQueries({ queryKey: queryKeys.engine });
      });
    }}>
      <label htmlFor="remove-relationship-why">{t.removeWhy}</label>
      <input id="remove-relationship-why" className="input" value={why} onChange={(event) => { setWhy(event.target.value); }} disabled={busy} required />
      <Button type="submit" className="btn-2" busy={busy} disabled={why.trim() === ''}>{t.remove}</Button>
      <button className="linkish" type="button" disabled={busy} onClick={() => { choose(null); }}>{t.cancelRemoval}</button>
    </form>}
    {result === null ? null : result.kind === 'done' ? <p role="status">{t.removalWaiting} <a href="#/decisions">{en.nav.decisions}</a></p>
      : <p role="alert" className="field-problem">{result.kind === 'refused' ? en.refused[result.code] : en.unreachable.title}</p>}
  </>;
}

/** Change a relationship (docs/designs/relationships.html): a sentence in the packs' words is
 * read by the engine, proposed with the sentence as its why, and waits on Decisions for a
 * person; what waits on this machine is listed. */
function Propose({ view }: { readonly view: RelationshipsView }) {
  const { client } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [sentence, setSentence] = useState('');
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  const words = view.link_kinds.flatMap((k) => [k.forward, k.back]);
  const propose = () => {
    const said = sentence.trim();
    if (said === '') { return; }
    setBusy(true);
    setOutcome(null);
    void engineChange(() => client.linkDraft(said)
      .then(async (draft) => ({ draft, list: await client.linkProposals() }))
      .then(({ draft, list }) => client.reviewRelationship(list.digest, { operation: 'propose_relationship', from: draft.from.id, relation: draft.relation, to: draft.to.id, why: said }))
      .then((review) => client.apply(review))).then((result) => {
      // The receipt first: refreshing every view may take a while, the answer is already in.
      setBusy(false);
      setOutcome(result);
      if (result.kind === 'done') { setSentence(''); }
      void cache.invalidateQueries({ queryKey: queryKeys.engine });
    });
  };
  return (
    <section className="rel-section" aria-labelledby="rel-change">
      <h3 id="rel-change" className="plate-title">{t.change}</h3>
      <form className="rel-ask" onSubmit={(e) => { e.preventDefault(); propose(); }}>
        <input className="input" aria-label={t.say} value={sentence} placeholder={t.example(view.machine.label, words[0] ?? '')} onChange={(e) => { setSentence(e.target.value); }} />
        <Button type="submit" className="btn-2" busy={busy} disabled={sentence.trim() === ''}>{t.propose}</Button>
      </form>
      {outcome === null ? null : outcome.kind === 'done' ? <p role="status">{t.proposedDone}</p> : (
        <p role="alert" className="field-problem">{outcome.kind === 'refused' ? t.proposeRefused[outcome.code] ?? refusedText(outcome) : en.unreachable.title}</p>
      )}
      {view.proposed.length === 0 ? null : (
        <ul className="plain stack stack-rows" aria-label={t.waiting}>
          {view.proposed.map((p) => <li key={p.id} className="rel-waiting"><Truncate text={`${p.from.label} ${p.word} ${p.to.label}`} /><small className="help"><Truncate text={t.waitsBy(p.by)} /></small></li>)}
        </ul>
      )}
      <p className="help">{t.changeHelp(words)}</p>
    </section>
  );
}

/** One rule with the signal that answers it, or why not, and Find it. */
function Rule({ rule, machine }: { readonly rule: KindRuleView; readonly machine: string }) {
  const found = rule.found.length > 0;
  const missing = rule.effect === 'must' && !found;
  const present = rule.effect === 'must_not' && found;
  return (
    <li className="rel-rule" data-state={missing ? 'missing' : present ? 'present' : undefined}>
      <span className="rel-mark" aria-hidden="true">{missing ? t.marks.missing : present ? t.marks.present : found ? t.marks.found : rule.effect === 'must_not' ? t.marks.none : t.marks.optional}</span>
      <span className="rel-rule-text">
        <span>{t.effects[rule.effect]} <strong>{rule.measures.join(t.or)}</strong></span>
        {found ? <small><Truncate text={rule.found.map((f) => (f.unit === null ? f.name : `${f.name} · ${f.unit}`)).join(t.and)} /></small> : missing ? <small><Truncate text={t.noSignal(machine)} /></small> : null}
      </span>
      <span className="rel-rule-state">{missing ? <a href={`#/site?tab=tags&q=${encodeURIComponent(machine)}`}>{t.findIt}</a> : present ? t.present : found ? t.found : rule.effect === 'must_not' ? t.noneGood : t.optional}</span>
    </li>
  );
}

/** The neighbourhood drawn: lines in an SVG, each box a button over it (keyboard order: what holds
 * it, what feeds it, what it feeds, its parts). The positions are data, set as CSS variables. */
function Graph({ view, open }: { readonly view: RelationshipsView; readonly open: (id: string) => void }) {
  const around = boxes(view);
  const place = (x: number, y: number) => (el: HTMLElement | null) => { el?.style.setProperty('--x', `${String(x)}%`); el?.style.setProperty('--y', `${String(y)}%`); };
  return (
    <div className="rel-graph">
      <svg className="rel-lines" viewBox={`0 0 ${String(PERCENT)} ${String(PERCENT)}`} preserveAspectRatio="none" aria-hidden="true">
        {around.map((b) => <line key={b.id} x1={MIDDLE} y1={ROW} x2={b.x} y2={b.y} className={b.missing ? 'rel-line rel-line-missing' : 'rel-line'} />)}
      </svg>
      {around.map((b) => <span key={`l:${b.id}`} className={b.missing ? 'rel-line-label rel-line-missing' : 'rel-line-label'} aria-hidden="true" ref={place((MIDDLE + b.x) / HALF, (ROW + b.y) / HALF)}>{b.line}</span>)}
      <span className="rel-box rel-self" ref={place(MIDDLE, ROW)}><Truncate text={view.machine.label} />{view.is_a[0] === undefined ? null : <small>{t.isAShort(view.is_a[0])}</small>}</span>
      {around.map((b) => b.node === null
        ? <span key={b.id} className="rel-box rel-missing" ref={place(b.x, b.y)}><Truncate text={b.label} /></span>
        : <button key={b.id} type="button" className="rel-box" ref={place(b.x, b.y)} aria-label={t.openMachine(b.line, b.label)} onClick={() => { if (b.node !== null) { open(b.node.id); } }}><Truncate text={b.label} />{b.sub === null ? null : <small>{b.sub}</small>}</button>)}
    </div>
  );
}
