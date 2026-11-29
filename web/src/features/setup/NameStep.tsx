import type { SetupDraftView, SetupEdit } from '../../api/types';
import { usePoll } from '../../app/engine';
import { FixedField } from '../../components/FixedField';
import { TextField } from '../../components/TextField';
import { en } from '../../strings/en';
import { StepFoot } from './StepPage';
import { Templates } from './Templates';
import { useDraftEdit } from './useDraftEdit';

const t = en.setup;

/** Name (step 1): what the site is called and the box it runs on. */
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
    const edits: SetupEdit[] = [];
    if (name !== view.draft.site_name) { edits.push({ edit: 'site_name', name }); }
    if (view.draft.unchecked_ask?.includes('name')) { edits.push({ edit: 'check_ask_step', step: 'name' }); }
    const finish = () => { onType(null); onDone(); };
    if (edits.length) { edit.chain(edits, finish); } else { finish(); }
  };
  const problem = edit.problem === t.badValue ? t.badName : edit.problem;
  const box = choices.kind === 'ready' ? choices.data.collector : null;
  const templates = choices.kind === 'ready' ? choices.data.templates : [];
  return (
    <form className="step-form" onSubmit={save} aria-label={t.step.name}>
      <div className="field-grid field-grid-2">
        <TextField id="site-name" label={t.siteName} placeholder={t.example} value={value} error={problem} onChange={(v) => { edit.clear(); onType(v); }} />
        {box === null ? null : <FixedField label={t.thisBox}><span className="mono">{box}</span></FixedField>}
      </div>
      {templates.length === 0 ? null : <Templates templates={templates} view={view} edit={edit} />}
      <StepFoot back={null} label={label} disabled={name === ''} busy={edit.busy} />
    </form>
  );
}
