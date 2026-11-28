// Check and sign (step 6): one group per step with its Edit, then one signature that applies the
// draft exactly as reviewed. Nothing ran before this; signing starts reading and sending.
import { useState, type ReactNode } from 'react';
import type { AdapterChoice, DraftChange, DraftConnection, SetupActiveConnection, SetupDraftView } from '../../api/types';
import { useEngine, usePoll } from '../../app/engine';
import { DetailList } from '../../components/DetailList';
import { Truncate } from '../../components/Truncate';
import { StatusBadge } from '../../components/StatusBadge';
import { en } from '../../strings/en';
import { StepFoot } from './StepPage';
import { STEPS, chosen, missing, type StepId } from './steps';
import { isFileField } from './ConnectionStep';
import { useDraftEdit } from './useDraftEdit';

const t = en.setup;
const r = t.row;

export function SignStep({ view, reload, back, onChange }: {
  readonly view: SetupDraftView;
  readonly reload: () => void;
  readonly back: () => void;
  readonly onChange: (step: StepId) => void;
}) {
  const { now } = useEngine();
  const [viewer] = usePoll((client, signal) => client.viewer(signal), 'viewer');
  const [choices] = usePoll((client, signal) => client.setupChoices(signal), 'setup_choices');
  const template = choices.kind === 'ready' ? (choices.data.templates.find((x) => x.id === view.draft.template) ?? null) : null;
  const edit = useDraftEdit(view, reload);
  const draft = view.draft;
  const [reviewed, setReviewed] = useState<string | null>(null);
  const revision = JSON.stringify([view.view, view.active?.revision]);
  const covers = [...draft.sources, ...draft.outputs].every((connection) =>
    !connection.replaces || view.active?.connections[connection.id] !== undefined);
  const known = (connection: DraftConnection) => choices.kind === 'ready'
    ? choices.data.adapters.find((adapter) => adapter.id === connection.adapter && adapter.version === connection.version)
    : undefined;
  const haveAdapterDetails = [...draft.sources, ...draft.outputs].every((c) => known(c) !== undefined);
  const open = STEPS.filter((s) => s !== 'sign' && missing(s, draft) !== '');
  const signed = draft.signed;
  const applied = signed?.ok === true && (draft.changed === null || draft.changed.at_ms <= signed.at_ms);
  const schema = choices.kind === 'ready' ? choices.data.schemas.find((s) => s.id === draft.schema) ?? null : null;
  const by = (part: string) => { const who: DraftChange | undefined = draft.parts[part]; return who === undefined ? null : t.byAt(who.by, en.at24(who.at_ms, now())); };
  const state = (c: DraftConnection, direction: 'in' | 'out') => (c.test === null ? <StatusBadge tone="none" label={t.notTested} /> : c.test.ok ? <StatusBadge tone="ok" label={direction === 'in' ? t.reading : t.checked} /> : <StatusBadge tone="fault" label={t.refusedTest} />);
  const connection = (c: DraftConnection, direction: 'in' | 'out') => ({
    label: c.id,
    value: <>{state(c, direction)}
      {c.test === null ? null : <span className="caption">{t.reviewTest(en.at24(c.test.at_ms, now()))}</span>}
      <ConnectionReview next={c} previous={view.active?.connections[c.id]} adapter={known(c)} />
    </>,
  });
  const secrets = draft.sources.reduce((n, c) => n + Object.keys(c.secrets).length, 0) + draft.outputs.reduce((n, c) => n + Object.keys(c.secrets).length, 0);
  const group = (title: string, step: StepId | null, who: string | null, rows: readonly { readonly label: string; readonly value: ReactNode }[]) => (
    <section className="rv-group" aria-label={title}>
      <div className="rv-head">
        <h3 className="plate-title">{title}</h3>
        {who === null ? null : <span className="help">{who}</span>}
        {step === null ? null : <button type="button" className="linkish" aria-label={t.changeStep(t.step[step])} onClick={() => { onChange(step); }}>{t.edit}</button>}
      </div>
      <DetailList rows={rows} truncateLabels />
    </section>
  );
  return (
    <div className="step-form">
      <details><summary>{t.setupDetails}</summary>
      <DetailList rows={[
        { label: t.savedRevision, value: <Truncate mono text={view.view} /> },
        { label: t.activeRevision, value: view.active === undefined || view.active === null
          ? covers ? t.noPriorConnection : t.priorUnavailable : <Truncate mono text={view.active.revision} /> },
      ]} />
      </details><div className="rv">
        {group(t.group.site, 'name', by('name'), [
          { label: r.name, value: <Truncate text={draft.site_name ?? t.next(t.missing.name)} /> },
          { label: r.box, value: choices.kind !== 'ready' || choices.data.collector === null ? null : <span className="mono">{choices.data.collector}</span> },
        ])}
        {group(t.group.schema, 'schema', by('schema'), [
          { label: r.starter, value: <Truncate text={draft.schema ?? t.next(t.missing.schema)} /> },
          { label: r.valueIs, value: schema === null ? null : <span className="mono">{schema.example}</span> },
        ])}
        {group(t.group.sources(draft.sources.length), 'sources', by('sources'), [
          ...draft.sources.map((c) => connection(c, 'in')),
          { label: r.secrets, value: secrets === 0 ? t.noSecrets : t.secretsKept(secrets) },
        ])}
        {group(t.group.tags, 'tags', null, [
          { label: r.points, value: chosen('tags', draft) },
        ])}
        {group(t.group.outputs(draft.outputs.length), 'outputs', by('outputs'), [
          ...draft.outputs.map((c) => connection(c, 'out')),
          { label: r.kept, value: r.keptValue },
        ])}
        {template === null ? null : group(t.fromTemplate(template.label), null, null, [
          ...view.draft.stack.map((starter) => ({ label: starter, value: t.starters[starter] ?? starter })),
          ...template.rules.map((rule) => ({ label: rule.name, value: <span className="help">{t.ruleOff}</span> })),
        ])}
        {group(t.group.starts, null, null, [
          { label: r.reading, value: r.readingValue },
          { label: r.signedBy, value: signed?.by ?? (viewer.kind === 'ready' ? viewer.data.person : null) },
        ])}
      </div>
      {signed === null ? null : (
        <p className={signed.ok ? 'state state-ok' : 'field-problem'} role="status">
          {signed.ok ? t.signedOk(signed.by, en.at24(signed.at_ms, now())) : t.signedFailed(en.at24(signed.at_ms, now()), signed.cause ?? '')}
        </p>
      )}
      {applied ? (
        // Signed as it stands: the next thing is to see it run; signing again is not offered.
        <div className="step-foot">
          <button type="button" className="btn-2" onClick={back}>{t.back}</button>
          <a className="btn" data-primary href="#/site">{t.toSite}</a>
        </div>
      ) : (
        <>
          {covers && haveAdapterDetails ? null : <p role="status">
            {covers ? t.adapterComparisonUnavailable : t.priorUnavailable} {t.signWithoutComparison}
          </p>}
          <label className="check"><input type="checkbox" checked={reviewed === revision}
            onChange={(event) => { setReviewed(event.target.checked ? revision : null); }} />{t.reviewAcknowledgement}</label>
          <StepFoot back={back} label={t.sign} disabled={open.length > 0 || reviewed !== revision} busy={edit.busy} problem={edit.problem}
            onGo={() => {
              if (reviewed !== revision) { return; }
              setReviewed(null);
              edit.submit({ edit: 'sign' }, () => undefined);
            }} />
        </>
      )}
    </div>
  );
}

export function ConnectionReview({ next, previous, adapter }: {
  readonly next: DraftConnection;
  readonly previous: SetupActiveConnection | undefined;
  readonly adapter: AdapterChoice | undefined;
}) {
  if (next.replaces && previous === undefined) {
    return <p>{t.priorUnavailable}</p>;
  }
  const fields = adapter?.setup.fields ?? [];
  const oldPoints = new Set(previous?.points ?? []);
  const newPoints = new Set(next.points);
  const before = previous?.values ?? {};
  const added = next.points.filter((point) => !oldPoints.has(point));
  const removed = [...oldPoints].filter((point) => !newPoints.has(point));
  return <details>
    <summary>{t.reviewDetails}</summary>
    <p className="help">{next.replaces ? t.reviewReplaces(next.adapter) : t.reviewAdds(next.adapter)}</p>
    <DetailList truncateLabels rows={fields.map((field) => {
      const masked = field.kind.type === 'reference' || isFileField(field) || next.secrets[field.id] !== undefined;
      const value = masked
        ? next.secrets[field.id] !== undefined || next.certificates[field.id] !== undefined ? t.reviewSecretChanged : t.reviewSecretKept
        : t.reviewValue(before[field.id] ?? null, next.values[field.id] ?? field.default);
      return { label: field.label, value: <Truncate text={value} /> };
    })} />
    <DetailList truncateLabels rows={[
      { label: t.reviewAddedPoints, value: <Truncate text={added.length === 0 ? en.absent : en.list(added)} /> },
      { label: t.reviewRemovedPoints, value: <Truncate text={removed.length === 0 ? en.absent : en.list(removed)} /> },
    ]} />
  </details>;
}
