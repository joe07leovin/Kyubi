// Decisions: one place for everything a person decides (v27 decisions.html). Filters by kind
// with counts; names grouped by machine with the reason once per group and one action per row;
// rule changes waiting for approval; one "Confirm N" at the foot for every name Kyubi proposes.
// How the names were checked is asked in that one question, never as a picker in the way.
// model versions waiting for approval, approved or refused here through review and apply.
// relations between machines proposed on Model, approved or turned down here.
// Waiting writes link to the existing approval detail in Site.
// machine kinds Kyubi proposes from evidence: set (asked how it was checked) or declined.
import { MappingRefusal } from '../../app/ConfirmationEvidence';
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import type { EvidenceKind, KindProposalView, MachineKindProposalsView, Review, LinkProposalsView, MappingEdit, UnsureTag, UnsureView, WaitingWrite } from '../../api/types';
import { sequence, useEngineChange, type Outcome, refusedText } from '../../app/change';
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
import { ScreenHeader } from '../../components/ScreenHeader';
import { Select } from '../../components/Select';
import { Table } from '../../components/Table';
import { Truncate } from '../../components/Truncate';
import { StatusBadge } from '../../components/StatusBadge';
import { TabPanel } from '../../components/TabPanel';
import type { Tab } from '../../components/ViewTabs';
import { within } from '../../lib/timers';
import { en } from '../../strings/en';
import { queryKeys } from '../../api/queryKeys';

const d = en.decisions;
type Filter = 'all' | 'names' | 'kinds' | 'rules' | 'relationships' | 'ontology' | 'writes' | 'learning';

interface Pending {
  readonly title: string;
  readonly view: string;
  readonly edits: (evidence: string | null) => readonly MappingEdit[];
}

export function DecisionsScreen() {
  const { state, reload, pages } = useUnsure();
  const [rules] = usePoll((client, signal) => client.rules(signal), 'rules');
  const [filter, setFilter] = useUrlState('filter', 'all');
  const { settings, client } = useEngine();
  const decide = useDecide(() => { pages.first(); reload(); });
  const [pending, setPending] = useState<Pending | null>(null);
  const waitingRules = rules.kind === 'ready' ? rules.data.items.filter((r) => r.waiting) : [];
  const [learning] = useLearning();
  const [links] = usePoll((client, signal) => client.linkProposals(signal), 'link-proposals');
  const [vocabulary] = usePoll((client, signal) => client.kindProposals(signal), 'kind-proposals');
  const inbox = vocabulary.kind === 'ready' ? vocabulary.data : null;
  const waitingLinks = links.kind === 'ready' ? links.data : null;
  const linkDecide = useLinkDecide();
  const [kinds] = usePoll((client, signal) => client.machineKindProposals(settings.page_items, signal), 'machine-kind-proposals');
  const waitingKinds = kinds.kind === 'ready' ? kinds.data : null;
  const kindDecline = useKindDecline();
  const waitingModels = learning.kind === 'ready' ? waitingVersions(learning.data) : [];
  const names = state.kind === 'ready' ? state.data.total : 0;
  // The same number as the rail's: one source.
  const all = useDecisionCount();
  const waitingWrites = useWaitingWrites();
  const writeTab: Tab<Filter> = { id: 'writes', label: d.kinds.writes, count: waitingWrites?.length };
  const tabs: Tab<Filter>[] = [
    { id: 'all', label: d.all, count: all },
    { id: 'names', label: d.kinds.names, count: names },
    ...(waitingKinds === null ? [] : [{ id: 'kinds' as const, label: d.kinds.kinds, count: waitingKinds.total }]),
    ...(rules.kind === 'ready' ? [{ id: 'rules' as const, label: d.kinds.rules, count: waitingRules.length }] : []),
    ...(waitingLinks === null ? [] : [{ id: 'relationships' as const, label: d.kinds.relationships, count: waitingLinks.total }]),
    { id: 'ontology', label: d.kinds.ontology, ...(inbox === null ? { soon: en.site.soon } : { count: inbox.total }) },
    ...(waitingWrites === undefined ? [] : [writeTab]),
    ...(learning.kind === 'ready' ? [{ id: 'learning' as const, label: d.kinds.learning, count: waitingModels.length }] : [{ id: 'learning' as const, label: d.kinds.learning, soon: en.site.soon }]),
  ];
  const shown: Filter = tabs.find((x) => x.id === filter && x.soon === undefined)?.id ?? 'all';
  return <>
    <ScreenHeader title={en.nav.decisions} />
    <TabPanel placement="page" label={d.filters} tabs={tabs} selected={shown} onSelect={setFilter}>
    {decide.said === null ? null : (
      <p className={decide.said.kind === 'done' ? 'state state-ok' : 'field-problem'} role="status">
        {decide.partial}
        {decide.said.kind === 'refused'
          ? decide.partial === null || decide.said.reason === 'evidence_unknown' ? <> <MappingRefusal outcome={decide.said} /></> : null
          : decide.partial === null && (decide.said.kind === 'done' ? en.model.done : en.unreachable.title)}
      </p>
    )}
    {pending === null || state.kind !== 'ready' ? null : (
      <Question pending={pending} kinds={state.data.evidence} busy={decide.busy} onCancel={() => { setPending(null); }} onConfirm={(evidence) => { decide.run(pending.view, pending.edits(evidence), () => { setPending(null); }); }} />
    )}
    {shown === 'ontology' || shown === 'rules' || shown === 'learning' || shown === 'relationships' || shown === 'writes' || shown === 'kinds' ? null : (
      <Show state={state}>
        {(view) => {
          const ready = view.page.items.filter(confirmable);
          const next = view.page.next;
          if (view.total === 0) {
            return shown === 'names' || waitingRules.length + waitingModels.length + (inbox?.total ?? 0) + (waitingLinks?.total ?? 0) + (waitingWrites?.length ?? 0) + (waitingKinds?.total ?? 0) === 0 ? <EmptyState text={d.empty} /> : null;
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
    {shown === 'kinds' && waitingKinds !== null && waitingKinds.items.length === 0 ? <EmptyState text={d.empty} /> : null}
    {kindDecline.said === null ? null : <p className={kindDecline.said.kind === 'done' ? 'state state-ok' : 'field-problem'} role="status">{kindDecline.said.kind === 'done' ? kindDecline.done : kindDecline.said.kind === 'refused' ? refusedText(kindDecline.said) : en.unreachable.title}</p>}
    {(shown === 'all' || shown === 'kinds') && waitingKinds !== null && waitingKinds.items.length > 0 && state.kind === 'ready' ? (
      <KindsWaiting view={waitingKinds} busy={decide.busy || kindDecline.busy} onSet={(p, kind) => { setPending(setKindIt(waitingKinds, p, kind)); }} onDecline={(p) => { kindDecline.run(() => client.reviewKindDecline(waitingKinds.digest, p.machine.id), d.kindDeclined); }} />
    ) : null}
    {(shown === 'all' || shown === 'kinds') && waitingKinds !== null && waitingKinds.rules.length > 0 ? (
      <table className="decisions">
        <caption className="sr-only">{d.rulesWaitingKinds(waitingKinds.rules.length)}</caption>
        <tbody>
          <tr className="decision-group"><th colSpan={3} scope="colgroup"><span className="kind">{d.kindKind}</span><strong>{d.rulesWaitingKinds(waitingKinds.rules.length)}</strong></th></tr>
          {waitingKinds.rules.map((r) => (
            <tr key={r.contains}>
              <td><strong>{d.kindRule(r.contains, r.kind)}</strong></td>
              <td className="help">{d.kindRuleFrom(r.from)}</td>
              <td className="end">
                <span className="acts">
                  <button type="button" className="btn-2" aria-label={d.declineRuleOf(r.contains, r.kind)} disabled={kindDecline.busy} onClick={() => { kindDecline.run(() => client.reviewKindRule(waitingKinds.digest, r.contains, false), d.ruleDone); }}>{en.documents.decline}</button>
                  <button type="button" className="btn-2" aria-label={d.confirmRuleOf(r.contains, r.kind)} disabled={kindDecline.busy} onClick={() => { kindDecline.run(() => client.reviewKindRule(waitingKinds.digest, r.contains, true), d.ruleDone); }}>{en.model.confirm}</button>
                </span>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    ) : null}
    {shown === 'relationships' && waitingLinks?.total === 0 ? <EmptyState text={d.empty} /> : null}
    {/* The receipt of the last decision stays on screen while the list reloads or empties. */}
    {linkDecide.said === null ? null : <p className={linkDecide.said.kind === 'done' ? 'state state-ok' : 'field-problem'} role="status">{linkDecide.said.kind === 'done' ? d.linkDone : linkDecide.said.kind === 'refused' ? refusedText(linkDecide.said) : en.unreachable.title}</p>}
    {(shown === 'all' || shown === 'relationships') && waitingLinks !== null && waitingLinks.total > 0 ? <LinksWaiting view={waitingLinks} decide={linkDecide} /> : null}
    {(shown === 'all' || shown === 'ontology') && inbox !== null && inbox.items.length > 0 ? <Table caption={d.kinds.ontology} rows={inbox.items} rowKey={(row) => JSON.stringify(row)} columns={[
      { key: 'tag', header: d.proposedTag, cell: (row) => <Truncate text={row[0]} /> },
      { key: 'axis', header: d.observedField, cell: (row) => row[1] },
    ]} /> : null}
    {shown === 'ontology' && inbox?.total === 0 ? <EmptyState text={d.empty} /> : null}
    {shown === 'learning' && waitingModels.length === 0 ? <EmptyState text={d.empty} /> : null}
    {(shown === 'all' || shown === 'learning') && learning.kind === 'ready' && waitingModels.length > 0 ? <ModelsWaiting view={learning.data.view} waiting={waitingModels} /> : null}
    {shown === 'ontology' || shown === 'names' || shown === 'kinds' || shown === 'learning' || shown === 'relationships' || shown === 'writes' || waitingRules.length === 0 ? null : (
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
  const { client } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Outcome | null>(null);
  return {
    busy,
    said,
    run: (view: string, proposal: string, approve: boolean) => {
      setBusy(true);
      setSaid(null);
      void engineChange(() => client.reviewRelationship(view, { operation: 'decide_relationship', proposal, approve }).then((review) => client.apply(review))).then((outcome) => {
        // The receipt first: refreshing every view may take a while, the answer is already in.
        setBusy(false);
        setSaid(outcome);
        void cache.invalidateQueries({ queryKey: queryKeys.engine });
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
                  <button type="button" className="btn-2" aria-label={d.turnDownOf(what)} disabled={decide.busy} onClick={() => { decide.run(view.digest, p.id, false); }}>{d.turnDown}</button>
                  <button type="button" className="btn-2" aria-label={d.approveOf(what)} disabled={decide.busy} onClick={() => { decide.run(view.digest, p.id, true); }}>{d.approve}</button>
                </span>
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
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

/** Machine kinds Kyubi proposes from evidence, each with why, which evidence decides it and what
 * it goes against; then machines nothing decides yet, with what would. */
function KindsWaiting({ view, busy, onSet, onDecline }: {
  readonly view: MachineKindProposalsView;
  readonly busy: boolean;
  readonly onSet: (proposal: KindProposalView, kind: string) => void;
  readonly onDecline: (proposal: KindProposalView) => void;
}) {
  return (
    <table className="decisions">
      <caption className="sr-only">{d.kindKind}</caption>
      <tbody>
        <tr className="decision-group"><th colSpan={3} scope="colgroup"><span className="kind">{d.kindKind}</span><strong>{d.kindsWaiting(view.total)}</strong></th></tr>
        {view.items.map((p) => {
          const best = p.best;
          const label = p.machine.label;
          return (
            <tr key={p.machine.id}>
              <td><strong>{label}</strong><span className="line">{best === null ? d.undecided : en.list([d.proposes(best.kind, best.percent), ...(p.now === null ? [] : [d.kindNow(p.now)])])}</span></td>
              <td className="help">
                {best === null ? p.would_decide : en.list([...best.reasons, ...(p.won_by === null ? [] : [d.wonBy[p.won_by] ?? p.won_by])])}
                {p.overruled.length === 0 ? null : <span className="line">{d.against(p.overruled)}</span>}
                {p.runner_up === null || best === null ? null : <span className="line">{d.next(p.runner_up.kind, p.runner_up.percent)}</span>}
              </td>
              <td className="end">
                {best === null ? null : (
                  <span className="acts">
                    <button type="button" className="btn-2" aria-label={d.declineKindOf(label, best.kind)} disabled={busy} onClick={() => { onDecline(p); }}>{en.documents.decline}</button>
                    <button type="button" className="btn-2" aria-label={d.setKindOf(label, best.kind)} disabled={busy} onClick={() => { onSet(p, best.kind); }}>{d.setKind(best.kind)}</button>
                  </span>
                )}
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}

function setKindIt(view: MachineKindProposalsView, p: KindProposalView, kind: string): Pending {
  return { title: d.kindTitle(p.machine.label, kind), view: view.view, edits: (evidence) => [{ edit: 'set_kind', machine: p.machine.id, kind, ...(evidence === null ? {} : { evidence }) }] };
}

/** A decision on Kinds that is not a name: a declined kind (kept with the evidence it was
 * declined on) or a site rule confirmed or declined. */
function useKindDecline() {
  const { client } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Outcome | null>(null);
  const [done, setDone] = useState('');
  return {
    busy,
    said,
    done,
    run: (review: () => Promise<Review>, doneWords: string) => {
      setBusy(true);
      setSaid(null);
      setDone(doneWords);
      void engineChange(() => review().then((reviewed) => client.apply(reviewed))).then((outcome) => {
        setBusy(false);
        setSaid(outcome);
        void cache.invalidateQueries({ queryKey: queryKeys.engine });
      });
    },
  };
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
          <Select id="decision-evidence" value={chosen} onChange={(e) => { setChosen(e.target.value); }}>
            {plain.map((k) => <option key={k.id} value={k.id}>{k.label}</option>)}
          </Select>
        </div>
      )}
    </ConfirmDialog>
  );
}

/** Several mapping edits in a row, each reviewed on the view the last one left. */
function useDecide(after: () => void) {
  const { client, settings } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<Outcome | null>(null);
  const [partial, setPartial] = useState<string | null>(null);
  return {
    busy,
    said,
    partial,
    run: (view: string, edits: readonly MappingEdit[], done: () => void) => {
      setBusy(true);
      setSaid(null);
      setPartial(null);
      void sequence(edits, async (edit, completed) => {
        const base = completed === 0 ? view : (await within(settings.change_wait_ms, (signal) => client.unsure({ after: null, limit: 1 }, signal))).view;
        return engineChange(() => client.review(base, edit).then((review) => client.apply(review)));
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
