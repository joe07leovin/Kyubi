import type { SetupDraftView } from '../../api/types';
import { TextField } from '../../components/TextField';
import { en } from '../../strings/en';
import { StepFoot } from './StepPage';
import { useDraftEdit } from './useDraftEdit';

const t = en.setup;

export function NameStep({ view, typed, onType, reload, onDone, label }: {
  readonly view: SetupDraftView;
  readonly typed: string | null;
  readonly onType: (value: string | null) => void;
  readonly reload: () => void;
  readonly onDone: () => void;
  readonly label: string;
}) {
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
  return (
    <form className="step-form" onSubmit={save} aria-label={t.step.name}>
      <TextField id="site-name" label={t.siteName} placeholder={t.example} value={value} error={problem} onChange={(v) => { edit.clear(); onType(v); }} />
      <StepFoot back={null} label={edit.busy ? t.saving : label} disabled={name === '' || edit.busy} />
    </form>
  );
}
