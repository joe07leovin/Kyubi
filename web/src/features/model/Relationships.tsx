// Model › a machine › Relationships (owner-approved docs/designs/relationships.html): the machine
// in the middle of what holds it, what it holds and what it feeds or is fed by; the same facts in
// words (the graph's text alternative); its kind's rules from the packs, each with the signal that
// answers it or Find it; and how a SQL output lays the model out. Every box is a button that
// opens that machine. Words come from the engine and its packs only.
import { usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import type { KindRuleView, PlantNode, RelationshipsView } from '../../api/types';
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
    ...view.fed_by.map((n, i) => ({ id: n.id, label: n.label, sub: n.class, x: LEFT, y: ROW + (i * (BOTTOM - ROW)) / Math.max(1, view.fed_by.length), line: t.fedBy, node: n, missing: false })),
    ...view.feeds.map((n, i) => ({ id: n.id, label: n.label, sub: n.class, x: RIGHT, y: ROW + (i * (BOTTOM - ROW)) / Math.max(1, view.feeds.length), line: t.feeds, node: n, missing: false })),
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
      <section className="plate rel-around" aria-labelledby="rel-around">
        <h3 id="rel-around" className="plate-title">{t.around(view.machine.label)}</h3>
        <Graph view={view} open={open} />
        <p className="help">{t.legend}</p>
      </section>
      <div className="rel-side">
        <section className="plate" aria-labelledby="rel-words">
          <h3 id="rel-words" className="plate-title">{t.inWords}</h3>
          <dl className="facts rel-words">
            {kind === null ? null : <><dt>{t.isA}</dt><dd>{view.is_a.join(t.chain)} <span className="help">{t.fromSchema(view.schema)}</span></dd></>}
            {view.part_of.length === 0 ? null : <><dt>{t.partOf}</dt><dd>{view.part_of.map((n, i) => <span key={n.id}>{i === 0 ? null : t.chain}<button type="button" className="linkish" onClick={() => { open(n.id); }}>{n.label}</button></span>)}</dd></>}
            {view.has_part.length === 0 ? null : <><dt>{t.hasPart}</dt><dd>{view.has_part.map((n, i) => <span key={n.id}>{i === 0 ? null : t.and}<button type="button" className="linkish" onClick={() => { open(n.id); }}>{n.label}</button></span>)}{view.has_part_not_shown > 0 ? <span className="help">{t.more(view.has_part_not_shown)}</span> : null}</dd></>}
            {view.feeds.length === 0 ? null : <><dt>{t.feeds}</dt><dd>{view.feeds.map((n) => n.label).join(t.and)}</dd></>}
            {view.fed_by.length === 0 ? null : <><dt>{t.fedBy}</dt><dd>{view.fed_by.map((n) => n.label).join(t.and)}</dd></>}
          </dl>
        </section>
        {kind === null || view.rules.length === 0 ? null : (
          <section className="plate" aria-labelledby="rel-rules">
            <h3 id="rel-rules" className="plate-title">{t.shouldHave(kind)}</h3>
            <ul className="plain stack stack-rows rel-rules">
              {view.rules.map((rule) => <Rule key={rule.sentence} rule={rule} machine={view.machine.label} />)}
            </ul>
            <p className="help">{t.fromSchema(view.schema)}</p>
          </section>
        )}
        {view.tables.length === 0 ? null : (
          <section className="plate" aria-labelledby="rel-db">
            <h3 id="rel-db" className="plate-title">{t.database}</h3>
            <pre className="rule-file rel-tables">{view.tables.map((table) => t.table(table.entity, table.columns.map((c) => { const to = table.references.find(([col]) => col === c); return to === undefined ? c : t.refers(c, to[1]); }))).join('\n')}</pre>
            <p className="help">{t.databaseHelp}</p>
          </section>
        )}
      </div>
    </div>
  );
}

/** One rule with the signal that answers it, or why not, and Find it. */
function Rule({ rule, machine }: { readonly rule: KindRuleView; readonly machine: string }) {
  const found = rule.found.length > 0;
  const missing = rule.effect === 'must' && !found;
  const present = rule.effect === 'must_not' && found;
  const state = missing ? 'warn' : present ? 'fault' : null;
  return (
    <li className="rel-rule" {...tone(state)}>
      <span className="rel-mark" aria-hidden="true">{missing ? t.marks.missing : present ? t.marks.present : found ? t.marks.found : rule.effect === 'must_not' ? t.marks.none : t.marks.optional}</span>
      <span className="rel-rule-text">
        <span>{t.effects[rule.effect]} <strong>{rule.measures.join(t.or)}</strong></span>
        <small>{found ? rule.found.map((f) => (f.unit === null ? f.name : `${f.name} · ${f.unit}`)).join(t.and) : missing ? t.noSignal(machine) : null}</small>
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
        ? <span key={b.id} className="rel-box rel-missing" {...tone('warn')} ref={place(b.x, b.y)}><Truncate text={b.label} /></span>
        : <button key={b.id} type="button" className="rel-box" ref={place(b.x, b.y)} aria-label={t.openMachine(b.line, b.label)} onClick={() => { if (b.node !== null) { open(b.node.id); } }}><Truncate text={b.label} />{b.sub === null ? null : <small>{b.sub}</small>}</button>)}
    </div>
  );
}
