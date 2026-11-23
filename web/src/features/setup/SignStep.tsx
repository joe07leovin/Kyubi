// Check and sign (step 6): one group per step with its Edit, then one signature that applies the
// draft exactly as reviewed. Nothing ran before this; signing starts reading and sending.
import type { ReactNode } from 'react';
import type { DraftChange, DraftConnection, SetupDraftView } from '../../api/types';
import { useEngine, usePoll } from '../../app/engine';
import { DetailList } from '../../components/DetailList';
import { StatusBadge } from '../../components/StatusBadge';
import { en } from '../../strings/en';
import { StepFoot } from './StepPage';
import { STEPS, chosen, missing, type StepId } from './steps';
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
  const open = STEPS.filter((s) => s !== 'sign' && missing(s, draft) !== '');
  const signed = draft.signed;
  const applied = signed?.ok === true && (draft.changed === null || draft.changed.at_ms <= signed.at_ms);
  const schema = choices.kind === 'ready' ? choices.data.schemas.find((s) => s.id === draft.schema) ?? null : null;
  const by = (part: string) => { const who: DraftChange | undefined = draft.parts[part]; return who === undefined ? null : t.byAt(who.by, en.at24(who.at_ms, now())); };
  const state = (c: DraftConnection, direction: 'in' | 'out') => (c.test === null ? <StatusBadge tone="none" label={t.notTested} /> : c.test.ok ? <StatusBadge tone="ok" label={direction === 'in' ? t.reading : t.checked} /> : <StatusBadge tone="fault" label={t.refusedTest} />);
  const secrets = draft.sources.reduce((n, c) => n + Object.keys(c.secrets).length, 0) + draft.outputs.reduce((n, c) => n + Object.keys(c.secrets).length, 0);
  const group = (title: string, step: StepId | null, who: string | null, rows: readonly { readonly label: string; readonly value: ReactNode }[]) => (
    <section className="plate rv-group" aria-label={title}>
      <div className="rv-head">
        <h3 className="plate-title">{title}</h3>
        {who === null ? null : <span className="help">{who}</span>}
        {step === null ? null : <button type="button" className="linkish" aria-label={t.changeStep(t.step[step])} onClick={() => { onChange(step); }}>{t.edit}</button>}
      </div>
      <DetailList rows={rows} />
    </section>
  );
  return (
    <div className="step-form">
      <div className="rv">
        {group(t.group.site, 'name', by('name'), [
          { label: r.name, value: draft.site_name ?? t.next(t.missing.name) },
          { label: r.box, value: choices.kind !== 'ready' || choices.data.collector === null ? null : <span className="mono">{choices.data.collector}</span> },
        ])}
        {group(t.group.schema, 'schema', by('schema'), [
          { label: r.starter, value: draft.schema ?? t.next(t.missing.schema) },
          { label: r.valueIs, value: schema === null ? null : <span className="mono">{schema.example}</span> },
        ])}
        {group(t.group.sources(draft.sources.length), 'sources', by('sources'), [
          ...draft.sources.map((c) => ({ label: c.id, value: state(c, 'in') })),
          { label: r.secrets, value: secrets === 0 ? t.noSecrets : t.secretsKept(secrets) },
        ])}
        {group(t.group.tags, 'tags', null, [
          { label: r.points, value: chosen('tags', draft) },
        ])}
        {group(t.group.outputs(draft.outputs.length), 'outputs', by('outputs'), [
          ...draft.outputs.map((c) => ({ label: c.id, value: state(c, 'out') })),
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
        <StepFoot back={back} label={edit.busy ? t.signing : t.sign} disabled={open.length > 0 || edit.busy} problem={edit.problem} onGo={() => { edit.submit({ edit: 'sign' }, () => undefined); }} />
      )}
    </div>
  );
}
