import type { SetupDraftView } from '../../api/types';
import { usePoll } from '../../app/engine';
import { FixedField } from '../../components/FixedField';
import { TextField } from '../../components/TextField';
import { en } from '../../strings/en';
import { StepFoot } from './StepPage';
import { useDraftEdit } from './useDraftEdit';

const t = en.setup;

/** Name (step 1): what the site is called, the box it runs on, and what it starts from. */
export function NameStep({ view, typed, onType, reload, onDone, label }: {
  readonly view: SetupDraftView;
  readonly typed: string | null;
  readonly onType: (value: string | null) => void;
  readonly reload: () => void;
  readonly onDone: () => void;
  readonly label: string;
}) {
  const [choices] = usePoll((client, signal) => client.setupChoices(signal), 'setup_choices');
  const edit = useDraftEdit(view, () => { onType(null); reload(); });
  const value = typed ?? view.draft.site_name ?? '';
  const name = value.trim();
  const save = (event: { preventDefault: () => void }) => {
    event.preventDefault();
    if (name === '') {
      return;
    }
    if (name === view.draft.site_name) {
      onType(null);
      onDone();
      return;
    }
    edit.submit({ edit: 'site_name', name }, () => { onType(null); onDone(); });
  };
  const problem = edit.problem === t.badValue ? t.badName : edit.problem;
  const box = choices.kind === 'ready' ? choices.data.collector : null;
  return (
    <form className="step-form" onSubmit={save} aria-label={t.step.name}>
      <div className="field-grid field-grid-2">
        <TextField id="site-name" label={t.siteName} placeholder={t.example} value={value} error={problem} onChange={(v) => { edit.clear(); onType(v); }} />
        <FixedField label={t.partOf} muted>{t.notInVersion}</FixedField>
        <FixedField label={t.thisBox}>{box === null ? en.absent : <span className="mono">{box}</span>}</FixedField>
        <FixedField label={t.timeZone} muted>{t.notInVersion}</FixedField>
      </div>
      <div className="step-block">
        <h3 className="caption">{t.startFrom}</h3>
        <div className="tiles">
          <span className="tile" data-selected="true">{t.emptySite}</span>
          <span className="tile tile-later">{t.templatesLater}</span>
        </div>
      </div>
      <StepFoot back={null} label={edit.busy ? t.saving : label} disabled={name === '' || edit.busy} />
    </form>
  );
}
