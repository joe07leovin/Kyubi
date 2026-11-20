import { useState } from 'react';
import type { SetupDraftView } from '../../api/types';
import { usePoll } from '../../app/engine';
import { Show } from '../../app/Polled';
import { ChoiceCards } from '../../components/ChoiceCards';
import { EmptyState } from '../../components/EmptyState';
import { en } from '../../strings/en';
import { StepFoot } from './StepPage';
import { useDraftEdit } from './useDraftEdit';

const t = en.setup;

/** Schema (step 2): how Kyubi exposes this site. The packs Kyubi has as tiles; the chosen one's
 * levels in order and how a value is named. */
export function SchemaStep({ view, reload, back, onDone, label }: {
  readonly view: SetupDraftView;
  readonly reload: () => void;
  readonly back: () => void;
  readonly onDone: () => void;
  readonly label: string;
}) {
  const [choices] = usePoll((client, signal) => client.setupChoices(signal), 'setup_choices');
  const [picked, setPicked] = useState<string | null>(null);
  const edit = useDraftEdit(view, reload);
  const selected = picked ?? view.draft.schema;
  const save = (event: { preventDefault: () => void }) => {
    event.preventDefault();
    if (selected === null) {
      return;
    }
    if (selected === view.draft.schema) {
      onDone();
      return;
    }
    edit.submit({ edit: 'schema', pack: selected }, () => { setPicked(null); onDone(); });
  };
  return (
    <form className="step-form" onSubmit={save} aria-label={t.step.schema}>
      <Show state={choices}>
        {(offer) => {
          if (offer.schemas.length === 0) {
            return <EmptyState text={t.noSchemas} />;
          }
          const shown = offer.schemas.find((s) => s.id === selected) ?? null;
          return <>
            <ChoiceCards
              label={t.schemaTiles}
              name="schema"
              selected={selected}
              onSelect={(id) => { edit.clear(); setPicked(id); }}
              choices={offer.schemas.map((s) => ({ id: s.id, title: s.id, flag: s.in_use ? t.inUse : null, detail: null }))}
              later={t.uploadTile}
              laterNote={t.notInVersion}
            />
            {shown === null ? null : <>
              <div className="step-block">
                <h3 id="schema-levels" className="caption">{t.levelsInOrder}</h3>
                {shown.levels.length === 0 ? <p className="help">{t.noLevels}</p> : (
                  <ol className="levels" aria-labelledby="schema-levels">{shown.levels.map((level) => <li key={level}><span className="chip">{level}</span></li>)}</ol>
                )}
              </div>
              <div className="step-block">
                <h3 className="caption">{t.valueNamed}</h3>
                <p className="mono path">{shown.example}</p>
              </div>
            </>}
            <div className="step-block">
              <h3 className="caption">{t.machineTypes}</h3>
              <p className="help">{t.notInVersion}</p>
            </div>
          </>;
        }}
      </Show>
      <StepFoot back={back} label={edit.busy ? t.saving : label} disabled={selected === null || edit.busy} problem={edit.problem} />
    </form>
  );
}
