import { OutsideReadings } from '../../app/OutsideReadings';
// Decisions links waiting tags to Site and handles rule, model, relationship and write approvals.
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import type { LinkProposalsView, WaitingWrite } from '../../api/types';
import { useEngineChange, type Outcome, refusedText } from '../../app/change';
import { useDecisionCount, useWaitingTagCount, useWaitingWrites } from '../../app/decisions';
import { useEngine, usePoll } from '../../app/engine';
import { learningKindLabel, Said, unansweredReadings, useLearning, useLearningChange, waitingVersions, type Waiting } from '../../app/learning';
import { writeReceiptHref } from '../../app/site';
import { useUrlState } from '../../app/url';
import { EmptyState } from '../../components/EmptyState';
import { ScreenHeader } from '../../components/ScreenHeader';
import { Table } from '../../components/Table';
import { Truncate } from '../../components/Truncate';
import { StatusBadge } from '../../components/StatusBadge';
import { TabPanel } from '../../components/TabPanel';
import type { Tab } from '../../components/ViewTabs';
import { en } from '../../strings/en';
import { queryKeys } from '../../api/queryKeys';

const d = en.decisions;
type Filter = 'all' | 'names' | 'rules' | 'relationships' | 'ontology' | 'writes' | 'learning';

export function DecisionsScreen() {
  const names = useWaitingTagCount();
  const [rules] = usePoll((client, signal) => client.rules(signal), 'rules');
  const [filter, setFilter] = useUrlState('filter', 'all');
  const waitingRules = rules.kind === 'ready' ? rules.data.items.filter((r) => r.waiting) : [];
  const [learning] = useLearning();
  const [links] = usePoll((client, signal) => client.linkProposals(signal), 'link-proposals');
  const [vocabulary] = usePoll((client, signal) => client.kindProposals(signal), 'kind-proposals');
  const inbox = vocabulary.kind === 'ready' ? vocabulary.data : null;
  const waitingLinks = links.kind === 'ready' ? links.data : null;
  const linkDecide = useLinkDecide();
  const outlierPacks = learning.kind === 'ready' ? learning.data.packs.filter((p) => p.ranges.some((r) => r.display?.outside.length)) : [];
  const unanswered = learning.kind === 'ready' ? unansweredReadings(learning.data) : 0;
  const waitingModels = learning.kind === 'ready' ? waitingVersions(learning.data) : [];
  // The same number as the rail's: one source.
  const all = useDecisionCount();
  const waitingWrites = useWaitingWrites();
  const writeTab: Tab<Filter> = { id: 'writes', label: d.kinds.writes, count: waitingWrites?.length };
  const tabs: Tab<Filter>[] = [
    { id: 'all', label: d.all, count: all },
    { id: 'names', label: d.kinds.names, count: names },
    ...(rules.kind === 'ready' ? [{ id: 'rules' as const, label: d.kinds.rules, count: waitingRules.length }] : []),
    ...(waitingLinks === null ? [] : [{ id: 'relationships' as const, label: d.kinds.relationships, count: waitingLinks.total }]),
    { id: 'ontology', label: d.kinds.ontology, ...(inbox === null ? { soon: en.site.soon } : { count: inbox.total }) },
    ...(waitingWrites === undefined ? [] : [writeTab]),
    ...(learning.kind === 'ready' ? [{ id: 'learning' as const, label: d.kinds.learning, count: waitingModels.length + unanswered }] : [{ id: 'learning' as const, label: d.kinds.learning, soon: en.site.soon }]),
  ];
  const shown: Filter = tabs.find((x) => x.id === filter && x.soon === undefined)?.id ?? 'all';
  return <>
    <ScreenHeader title={en.nav.decisions} />
    <TabPanel placement="page" label={d.filters} tabs={tabs} selected={shown} onSelect={setFilter}>
    {(shown === 'all' || shown === 'names') && names !== undefined && names > 0 ? <a href="#/site?tab=tags">{en.tags.waiting(names)}</a> : null}
    {shown === 'names' && names === 0 || shown === 'all' && all === 0 ? <EmptyState text={d.empty} /> : null}
    {shown === 'relationships' && waitingLinks?.total === 0 ? <EmptyState text={d.empty} /> : null}
    {/* The receipt of the last decision stays on screen while the list reloads or empties. */}
    {linkDecide.said === null ? null : <p className={linkDecide.said.kind === 'done' ? 'state state-ok' : 'field-problem'} role="status">{linkDecide.said.kind === 'done' ? d.linkDone : linkDecide.said.kind === 'refused' ? refusedText(linkDecide.said) : en.unreachable.title}</p>}
    {(shown === 'all' || shown === 'relationships') && waitingLinks !== null && waitingLinks.total > 0 ? <LinksWaiting view={waitingLinks} decide={linkDecide} /> : null}
    {(shown === 'all' || shown === 'ontology') && inbox !== null && inbox.items.length > 0 ? <Table caption={d.kinds.ontology} rows={inbox.items} rowKey={(row) => JSON.stringify(row)} columns={[
      { key: 'tag', header: d.proposedTag, cell: (row) => <Truncate text={row[0]} /> },
      { key: 'axis', header: d.observedField, cell: (row) => row[1] },
    ]} /> : null}
    {shown === 'ontology' && inbox?.total === 0 ? <EmptyState text={d.empty} /> : null}
    {shown === 'learning' && waitingModels.length === 0 && outlierPacks.length === 0 ? <EmptyState text={d.empty} /> : null}
    {(shown === 'learning' || shown === 'all') && learning.kind === 'ready' ? outlierPacks.map((pack) => <section key={pack.id} aria-label={pack.label}><h2>{pack.label}</h2><OutsideReadings pack={pack} digest={learning.data.view} /></section>) : null}
    {(shown === 'all' || shown === 'learning') && learning.kind === 'ready' && waitingModels.length > 0 ? <ModelsWaiting view={learning.data.view} waiting={waitingModels} /> : null}
    {shown === 'ontology' || shown === 'names' || shown === 'learning' || shown === 'relationships' || shown === 'writes' || waitingRules.length === 0 ? null : (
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
              <td className="help">{en.list([en.learning.score(version.held_out_fit, version.held_out), en.learning.rowLine(learningKindLabel(pack), pack.inputs), en.at24(version.to_ms, now())])}</td>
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
