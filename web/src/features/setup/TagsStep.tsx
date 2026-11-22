// Tag names (step 4): the Names parts from Model, the same component, on the same engine
// view: Kyubi's guesses, look-alikes confirmed together, a correction, the words it does not know.
import { Naming, Words, useUnsure } from '../../app/Naming';
import { en } from '../../strings/en';
import { NameGroups } from '../../app/NameGroups';
import { StepFoot } from './StepPage';

const t = en.setup;

export function TagsStep({ back, onDone, label }: { readonly back: () => void; readonly onDone: () => void; readonly label: string }) {
  const naming = useUnsure();
  return (
    <div className="step-form">
      <NameGroups />
      <Naming {...naming} />
      <Words />
      <p className="help">{t.tagsMissing}</p>
      <StepFoot back={back} label={label} disabled={false} onGo={onDone} />
    </div>
  );
}
