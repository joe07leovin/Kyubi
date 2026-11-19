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

/** The schema packs Kyubi has, each with its levels and how a value is named; one is chosen. */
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
        {(offer) => offer.schemas.length === 0 ? <EmptyState text={t.noSchemas} /> : (
          <ChoiceCards
            label={t.schemas}
            name="schema"
            selected={selected}
            onSelect={(id) => { edit.clear(); setPicked(id); }}
            choices={offer.schemas.map((s) => ({
              id: s.id,
              title: s.id,
              flag: s.in_use ? t.inUse : null,
              detail: <>
                <span>{s.levels.length === 0 ? t.noLevels : s.levels.join(t.levelJoin)}</span>
                <span className="help">{t.named}</span>
                <span className="mono">{s.example}</span>
              </>,
            }))}
          />
        )}
      </Show>
      <div className="plan">
        <p className="plan-title">{t.upload}</p>
        <EmptyState text={t.uploadMissing} />
      </div>
      <StepFoot back={back} label={edit.busy ? t.saving : label} disabled={selected === null || edit.busy} problem={edit.problem} />
    </form>
  );
}
