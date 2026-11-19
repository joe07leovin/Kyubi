// Check and sign (step 6): every part as chosen, by whom, then one signature that applies the
// draft exactly as reviewed. Nothing ran before this; signing starts reading and sending.
import type { SetupDraftView } from '../../api/types';
import { useEngine } from '../../app/engine';
import { Table } from '../../components/Table';
import { en } from '../../strings/en';
import { StepFoot } from './StepPage';
import { STEPS, chosen, missing, type StepId } from './steps';
import { useDraftEdit } from './useDraftEdit';

const t = en.setup;
const PARTS: Readonly<Partial<Record<StepId, string>>> = { name: 'name', schema: 'schema', sources: 'sources', outputs: 'outputs' };

export function SignStep({ view, reload, back, onChange }: {
  readonly view: SetupDraftView;
  readonly reload: () => void;
  readonly back: () => void;
  readonly onChange: (step: StepId) => void;
}) {
  const { now } = useEngine();
  const edit = useDraftEdit(view, reload);
  const draft = view.draft;
  const rows = STEPS.filter((s) => s !== 'sign');
  const open = rows.filter((s) => missing(s, draft) !== '');
  const signed = draft.signed;
  const applied = signed?.ok === true && (draft.changed === null || draft.changed.at_ms <= signed.at_ms);
  const sign = () => {
    edit.submit({ edit: 'sign' }, () => undefined);
  };
  return (
    <div className="step-form">
      <Table
        caption={t.summary}
        rows={rows}
        rowKey={(s) => s}
        columns={[
          { key: 'part', header: t.summaryColumns.part, cell: (s) => t.step[s] },
          { key: 'value', header: t.summaryColumns.value, cell: (s) => (missing(s, draft) === '' ? chosen(s, draft) || t.nothingNeeded : t.next(missing(s, draft))) },
          { key: 'by', header: t.summaryColumns.by, cell: (s) => { const part = PARTS[s]; const who = part === undefined ? undefined : draft.parts[part]; return who === undefined ? en.absent : t.byAt(who.by, en.at24(who.at_ms, now())); } },
          { key: 'change', header: t.summaryColumns.change, cell: (s) => <button type="button" className="linkish" onClick={() => { onChange(s); }}>{t.changeStep(t.step[s])}</button> },
        ]}
      />
      <p className="help">{t.signMeans}</p>
      {signed === null ? null : (
        <p className={signed.ok ? 'help' : 'field-problem'} role="status">
          {signed.ok ? t.signedOk(signed.by, en.at24(signed.at_ms, now())) : t.signedFailed(en.at24(signed.at_ms, now()), signed.cause ?? '')}
        </p>
      )}
      {applied ? (
        // Signed as it stands: the next thing is to see it run; signing again is not offered.
        <div className="step-foot">
          <button type="button" className="btn-2" onClick={back}>{t.back}</button>
          <a className="btn" data-primary href="#/sources">{t.toSources}</a>
        </div>
      ) : (
        <StepFoot back={back} label={edit.busy ? t.signing : t.sign} disabled={open.length > 0 || edit.busy} problem={edit.problem} onGo={sign} />
      )}
    </div>
  );
}
