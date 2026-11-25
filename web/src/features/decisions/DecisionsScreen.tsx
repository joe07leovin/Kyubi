// Decisions: one place for everything a person decides (v27 decisions.html). Filters by kind
// with counts; names grouped by machine with the reason once per group and one action per row;
// rule changes waiting for approval; one "Confirm N" at the foot for every name Kyubi proposes.
// How the names were checked is asked in that one question, never as a picker in the way.
// model versions waiting for approval, approved or refused here through review and apply.
// relations between machines proposed on Model, approved or turned down here.
// rules of the ontology the knowledge graph breaks, kept here as exceptions (with why) or fixed.
// Waiting writes link to the existing approval detail in Site.
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import type { EvidenceKind, LinkProposalsView, MappingEdit, RelationshipChange, UnsureTag, UnsureView, ViolationView, ViolationsView, WaitingWrite } from '../../api/types';
import { sequence, useEngineChange, type Outcome, refusedText } from '../../app/change';
import { useBreaksGate } from '../../app/breaks';
import { useDecisionCount, useWaitingWrites } from '../../app/decisions';
import { useUnsure } from '../../app/Naming';
import { useEngine, usePoll } from '../../app/engine';
import { Said, useLearning, useLearningChange, waitingVersions, type Waiting } from '../../app/learning';
import { Show } from '../../app/Polled';
import { writeReceiptHref } from '../../app/site';
import { useUrlState } from '../../app/url';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { DecisionTable, confirmable } from '../../components/DecisionTable';
import { EmptyState } from '../../components/EmptyState';
import { Pager } from '../../components/Pager';
import { breachWords, RuleBreaks } from '../../components/RuleBreaks';
import { ScreenHeader } from '../../components/ScreenHeader';
import { Table } from '../../components/Table';
import { Truncate } from '../../components/Truncate';
import { StatusBadge } from '../../components/StatusBadge';
import { TabPanel } from '../../components/TabPanel';
import type { Tab } from '../../components/ViewTabs';
import { within } from '../../lib/timers';
import { en } from '../../strings/en';
import { queryKeys } from '../../api/queryKeys';

const d = en.decisions;
type Filter = 'all' | 'names' | 'rules' | 'relationships' | 'ontology' | 'writes' | 'learning';

interface Pending {
  readonly title: string;
  readonly view: string;
  readonly edits: (evidence: string | null) => readonly MappingEdit[];
}

export function DecisionsScreen() {
  const { state, reload, pages } = useUnsure();
  const [rules] = usePoll((client, signal) => client.rules(signal), 'rules');
  const [filter, setFilter] = useUrlState('filter', 'all');
  const { settings } = useEngine();
  const decide = useDecide(() => { pages.first(); reload(); });
  const [pending, setPending] = useState<Pending | null>(null);
  const waitingRules = rules.kind === 'ready' ? rules.data.items.filter((r) => r.waiting) : [];
  const [learning] = useLearning();
  const [links] = usePoll((client, signal) => client.linkProposals(signal), 'link-proposals');
  const waitingLinks = links.kind === 'ready' ? links.data : null;
  const linkDecide = useLinkDecide();
  const [broken] = usePoll((client, signal) => client.violations(signal), 'violations');
  const breaks = broken.kind === 'ready' ? broken.data : null;
  const waitingModels = learning.kind === 'ready' ? waitingVersions(learning.data) : [];
  const names = state.kind === 'ready' ? state.data.total : 0;
  // The same number as the rail's: one source.
  const all = useDecisionCount();
  const waitingWrites = useWaitingWrites();
  const writeTab: Tab<Filter> = { id: 'writes', label: d.kinds.writes, count: waitingWrites?.length };
  const tabs: Tab<Filter>[] = [
    { id: 'all', label: d.all, count: all },
    { id: 'names', label: d.kinds.names, count: names },
    ...(rules.kind === 'ready' ? [{ id: 'rules' as const, label: d.kinds.rules, count: waitingRules.length }] : []),
    ...(waitingLinks === null ? [] : [{ id: 'relationships' as const, label: d.kinds.relationships, count: waitingLinks.total }]),
    ...(breaks === null ? [] : [{ id: 'ontology' as const, label: d.kinds.ontology, count: breaks.total }]),
    ...(waitingWrites === undefined ? [] : [writeTab]),
    ...(learning.kind === 'ready' ? [{ id: 'learning' as const, label: d.kinds.learning, count: waitingModels.length }] : [{ id: 'learning' as const, label: d.kinds.learning, soon: en.site.soon }]),
  ];
  const shown: Filter = tabs.find((x) => x.id === filter && x.soon === undefined)?.id ?? 'all';
  return <>
    <ScreenHeader title={en.nav.decisions} />
    <TabPanel label={d.filters} tabs={tabs} selected={shown} onSelect={setFilter}>
    {decide.said === null ? null : <p className={decide.said.kind === 'done' ? 'state state-ok' : 'field-problem'} role="status">{decide.partial ?? (decide.said.kind === 'done' ? en.model.done : decide.said.kind === 'refused' ? refusedText(decide.said) : en.unreachable.title)}</p>}
    {decide.dialog}
    {pending === null || state.kind !== 'ready' || decide.dialog !== null ? null : (
      <Question pending={pending} kinds={state.data.evidence} busy={decide.busy} onCancel={() => { setPending(null); }} onConfirm={(evidence) => { decide.run(pending.view, pending.edits(evidence), () => { setPending(null); }); }} />
    )}
    {shown === 'rules' || shown === 'learning' || shown === 'relationships' || shown === 'writes' || shown === 'ontology' ? null : (
      <Show state={state}>
        {(view) => {
          const ready = view.page.items.filter(confirmable);
          const next = view.page.next;
          if (view.total === 0) {
            return shown === 'names' || waitingRules.length + waitingModels.length + (waitingLinks?.total ?? 0) + (waitingWrites?.length ?? 0) + (breaks?.total ?? 0) === 0 ? <EmptyState text={d.empty} /> : null;
          }
          return <>
            {view.total > view.page.items.length ? (
              <Pager what={d.names} index={pages.index} pageItems={settings.page_items} shown={view.page.items.length} total={view.total} onPrevious={pages.index === 0 ? null : pages.previous} onNext={next === null ? null : () => { pages.next(next); }} />
            ) : null}
            <DecisionTable view={view} onCorrect={(tag, cells) => { setPending(correctIt(view, tag, cells)); }} onConfirm={(tags) => { setPending(confirmAll(view, tags)); }} />
            {ready.length === 0 ? null : (
              <div className="step-foot">
                <span className="help">{d.waiting(view.total)}</span>
                <button type="button" className="btn" data-primary disabled={decide.busy} onClick={() => { setPending(confirmAll(view, ready)); }}>{d.confirm(ready.length)}</button>
              </div>
            )}
          </>;
        }}
      </Show>
    )}
    {shown === 'relationships' && waitingLinks?.total === 0 ? <EmptyState text={d.empty} /> : null}
    {/* The receipt of the last decision stays on screen while the list reloads or empties. */}
    {linkDecide.said === null ? null : <p className={linkDecide.said.kind === 'done' ? 'state state-ok' : 'field-problem'} role="status">{linkDecide.said.kind === 'done' ? linkDecide.done : linkDecide.said.kind === 'refused' ? refusedText(linkDecide.said) : en.unreachable.title}</p>}
    {linkDecide.dialog}
    {(shown === 'all' || shown === 'relationships') && waitingLinks !== null && waitingLinks.total > 0 ? <LinksWaiting view={waitingLinks} decide={linkDecide} /> : null}
    {shown === 'ontology' && breaks?.total === 0 ? <EmptyState text={d.empty} /> : null}
    {(shown === 'all' || shown === 'ontology') && breaks !== null && breaks.total > 0 ? <BreaksWaiting view={breaks} decide={linkDecide} /> : null}
    {shown === 'learning' && waitingModels.length === 0 ? <EmptyState text={d.empty} /> : null}
    {(shown === 'all' || shown === 'learning') && learning.kind === 'ready' && waitingModels.length > 0 ? <ModelsWaiting view={learning.data.view} waiting={waitingModels} /> : null}
    {shown === 'names' || shown === 'learning' || shown === 'relationships' || shown === 'writes' || shown === 'ontology' || waitingRules.length === 0 ? null : (
      <table className="decisions">
        <caption className="sr-only">{d.ruleKind}</caption>
        <tbody>
          <tr className="decision-group"><th colSpan={3} scope="colgroup"><span className="kind">{d.ruleKind}</span><strong>{d.rulesWaiting(waitingRules.length)}</strong></th></tr>
          {waitingRules.map((rule) => (
            <tr key={rule.id}>
              <td>{rule.name}</td>
              <td className="help">{rule.summary}</td>
              <td className="end"><a className="btn-2" href={`#/rules?rule=${encodeURIComponent(rule.id)}&tab=change`}>{d.openRule}</a></td>
            </tr>
          ))}
        </tbody>
      </table>
    )}
    {shown === 'writes' && waitingWrites?.length === 0 ? <EmptyState text={d.empty} /> : null}
    {(shown === 'all' || shown === 'writes') && waitingWrites !== undefined && waitingWrites.length > 0
      ? <WritesWaiting rows={waitingWrites} /> : null}
    </TabPanel>
  </>;
}

function WritesWaiting({ rows }: { readonly rows: readonly WaitingWrite[] }) {
  const { now } = useEngine();
  const w = en.writes;
  return <Table caption={d.writeWaiting} rows={rows} rowKey={(row) => row.id} columns={[
    { key: 'target', header: w.receiptTarget, cell: (row) => <Truncate text={w.write(row.source, row.address, row.value)} /> },
    { key: 'requester', header: w.requested, cell: (row) => <Truncate text={row.by} /> },
    { key: 'expires', header: w.receiptExpiry, cell: (row) => <time dateTime={new Date(row.expires_ms).toISOString()}>{en.when(row.expires_ms, now())}</time> },
    { key: 'state', header: w.receiptOutcome, cell: () => <StatusBadge tone="warn" label={w.waiting} /> },
    { key: 'open', header: d.columns.action, cell: (row) => <a className="btn-2" href={writeReceiptHref(row.id)}>{d.reviewWrite}</a> },
  ]} />;
}

/** A decision on a relation between machines, held by the screen: its receipt stays while the
 * list reloads or empties. */
function useLinkDecide() {
  const { client, settings } = useEngine();
  const engineChange = useEngineChange();
  const gate = useBreaksGate(client, settings.change_wait_ms);
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Outcome | null>(null);
  const [done, setDone] = useState('');
  return {
    busy,
    said,
    done,
    dialog: gate.dialog,
    /** Decide a waiting relation, or keep a breach as an exception; approving one that breaks
     * a rule of the ontology is asked about first. */
    run: (view: string, relationship: RelationshipChange, doneWords: string) => {
      setBusy(true);
      setSaid(null);
      setDone(doneWords);
      void gate.run(() => client.reviewRelationship(view, relationship), engineChange).then((outcome) => {
        // The receipt first: refreshing every view may take a while, the answer is already in.
        setBusy(false);
        setSaid(outcome);
        if (outcome !== null) { void cache.invalidateQueries({ queryKey: queryKeys.engine }); }
      });
    },
  };
}

/** Relations between machines waiting for a person: each approved (sealed as confirmed, with
 * who) or turned down, on the list it was shown on. */
function LinksWaiting({ view, decide }: { readonly view: LinkProposalsView; readonly decide: ReturnType<typeof useLinkDecide> }) {
  const { now } = useEngine();
  return (
    <table className="decisions">
      <caption className="sr-only">{d.linkKind}</caption>
      <tbody>
        <tr className="decision-group"><th colSpan={3} scope="colgroup"><span className="kind">{d.linkKind}</span><strong>{d.linksWaiting(view.total)}</strong></th></tr>
        {view.items.map((p) => {
          const what = p.remove ? d.linkRemoval(p.from.label, p.word, p.to.label) : d.link(p.from.label, p.word, p.to.label);
          return (
            <tr key={p.id}>
              <td>{what}</td>
              <td className="help">{en.list([p.why, d.proposedBy(p.by), en.at24(p.at_ms, now())])}</td>
              <td className="end">
                <span className="acts">
                  <button type="button" className="btn-2" aria-label={d.turnDownOf(what)} disabled={decide.busy} onClick={() => { decide.run(view.digest, { operation: 'decide_relationship', proposal: p.id, approve: false }, d.linkDone); }}>{d.turnDown}</button>
                  <button type="button" className="btn-2" aria-label={d.approveOf(what)} disabled={decide.busy} onClick={() => { decide.run(view.digest, { operation: 'decide_relationship', proposal: p.id, approve: true }, d.linkDone); }}>{d.approve}</button>
                </span>
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

/** Rules of the ontology the knowledge graph breaks: each fixed elsewhere (the relation or the
 * signal confirmed, the kind changed) or kept here as an exception, with why, sealed. */
function BreaksWaiting({ view, decide }: { readonly view: ViolationsView; readonly decide: ReturnType<typeof useLinkDecide> }) {
  const [keeping, setKeeping] = useState<ViolationView | null>(null);
  const [why, setWhy] = useState('');
  return <>
    <table className="decisions">
      <caption className="sr-only">{d.ontologyKind}</caption>
      <tbody>
        <tr className="decision-group"><th colSpan={2} scope="colgroup"><span className="kind">{d.ontologyKind}</span><strong>{d.breaksWaiting(view.total)}</strong><span className="help"> {d.fixHelp}</span></th></tr>
        <tr><td colSpan={2}>
          <RuleBreaks items={view.items} action={(v) => {
            const what = breachWords(v);
            return <span className="acts">
              <a className="btn-2" aria-label={d.openNodeOf(v.node.label)} href={`#/model?tab=ontology&view=knowledge&node=${encodeURIComponent(v.node.id)}`}>{d.openNode}</a>
              <button type="button" className="btn-2" aria-label={d.keepOf(what)} disabled={decide.busy} onClick={() => { setWhy(''); setKeeping(v); }}>{d.keep}</button>
            </span>;
          }} />
        </td></tr>
      </tbody>
    </table>
    {keeping === null ? null : (
      <ConfirmDialog title={d.keepTitle} body={d.keepBody} confirmLabel={en.model.confirm} cancelLabel={en.model.cancel} busy={decide.busy || why.trim() === ''} onCancel={() => { setKeeping(null); }} onConfirm={() => {
        decide.run(view.digest, { operation: 'accept_violation', node: keeping.node.id, rule: keeping.rule, other: keeping.other?.id ?? null, why: why.trim() }, d.keepDone);
        setKeeping(null);
      }}>
        <RuleBreaks items={[keeping]} />
        <div className="field">
          <label htmlFor="keep-why">{d.why}</label>
          <input id="keep-why" className="input" value={why} onChange={(e) => { setWhy(e.target.value); }} />
        </div>
      </ConfirmDialog>
    )}
  </>;
}

/** Model versions waiting for a person: each approved or refused on the view it was shown on. */
function ModelsWaiting({ view, waiting }: { readonly view: string; readonly waiting: readonly Waiting[] }) {
  const decide = useLearningChange();
  const { now } = useEngine();
  return <>
    <Said decide={decide} done={d.learningDone} />
    <table className="decisions">
      <caption className="sr-only">{d.learningKind}</caption>
      <tbody>
        <tr className="decision-group"><th colSpan={3} scope="colgroup"><span className="kind">{d.learningKind}</span><strong>{d.learningWaiting(waiting.length)}</strong></th></tr>
        {waiting.map(({ pack, version }) => {
          const what = d.version(pack.label, en.learning.versionWord(version.version));
          return (
            <tr key={version.id}>
              <td>{what}</td>
              <td className="help">{en.list([en.learning.score(version.held_out_fit, version.held_out), en.learning.rowLine(en.learning.kinds[pack.kind], pack.inputs), en.at24(version.to_ms, now())])}</td>
              <td className="end">
                <span className="acts">
                  <button type="button" className="btn-2" aria-label={d.refuseOf(what)} disabled={decide.busy} onClick={() => { decide.run(view, 'model', version.id, { change: 'refuse' }); }}>{d.refuse}</button>
                  <button type="button" className="btn-2" aria-label={d.approveOf(what)} disabled={decide.busy} onClick={() => { decide.run(view, 'model', version.id, { change: 'approve' }); }}>{d.approve}</button>
                </span>
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  </>;
}

function confirmAll(view: UnsureView, ready: readonly UnsureTag[]): Pending {
  return { title: d.confirmTitle(ready.length), view: view.view, edits: (evidence) => ready.map((tag) => ({ edit: 'confirm', tag: tag.tag, ...(evidence === null ? {} : { evidence }) })) };
}

function correctIt(view: UnsureView, tag: UnsureTag, cells: Record<string, string>): Pending {
  return { title: d.changeTitle(tag.name), view: view.view, edits: (evidence) => [{ edit: 'correct', tag: tag.tag, cells, ...(evidence === null ? {} : { evidence }) }] };
}

/** The one question before the names are recorded, with how they were checked. */
function Question({ pending, kinds, busy, onConfirm, onCancel }: {
  readonly pending: Pending;
  readonly kinds: readonly EvidenceKind[];
  readonly busy: boolean;
  readonly onConfirm: (evidence: string | null) => void;
  readonly onCancel: () => void;
}) {
  // A kind that needs the tag seen moving after a request is asked machine by machine on Model.
  const plain = kinds.filter((k) => !k.needs_shift);
  const [chosen, setChosen] = useState(plain[0]?.id ?? '');
  return (
    <ConfirmDialog title={pending.title} body={d.confirmBody} confirmLabel={busy ? en.model.working : en.model.confirm} cancelLabel={en.model.cancel} busy={busy || (plain.length > 0 && chosen === '')} onCancel={onCancel} onConfirm={() => { onConfirm(plain.length === 0 ? null : chosen); }}>
      {plain.length === 0 ? null : (
        <div className="field">
          <label htmlFor="decision-evidence">{d.checked}</label>
          <select id="decision-evidence" className="select" value={chosen} onChange={(e) => { setChosen(e.target.value); }}>
            {plain.map((k) => <option key={k.id} value={k.id}>{k.label}</option>)}
          </select>
        </div>
      )}
    </ConfirmDialog>
  );
}

/** Several mapping edits in a row, each reviewed on the view the last one left. */
function useDecide(after: () => void) {
  const { client, settings } = useEngine();
  const engineChange = useEngineChange();
  const gate = useBreaksGate(client, settings.change_wait_ms);
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Outcome | null>(null);
  const [partial, setPartial] = useState<string | null>(null);
  return {
    busy,
    said,
    partial,
    dialog: gate.dialog,
    run: (view: string, edits: readonly MappingEdit[], done: () => void) => {
      setBusy(true);
      setSaid(null);
      setPartial(null);
      void sequence(edits, async (edit, completed) => {
        const base = completed === 0 ? view : (await within(settings.change_wait_ms, (signal) => client.unsure({ after: null, limit: 1 }, signal))).view;
        // A name that would break a rule of the ontology is asked about first; going back
        // leaves that one unconfirmed and goes on with the rest.
        return (await gate.run(() => client.review(base, edit), engineChange)) ?? { kind: 'done' };
      }).then(({ outcome, completed }) => {
        setBusy(false);
        setSaid(outcome);
        if (outcome.kind !== 'done' && completed > 0) { setPartial(en.changePartial(completed, edits.length)); }
        done();
        after();
        void cache.invalidateQueries({ queryKey: queryKeys.engine });
      });
    },
  };
}
