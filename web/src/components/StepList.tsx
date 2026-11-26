import { Truncate } from './Truncate';

export type StepState = 'done' | 'current' | 'later';

export interface StepItem {
  readonly id: string;
  readonly title: string;
  readonly state: StepState;
  /** Done: what was chosen. Otherwise nothing. */
  readonly line: string | null;
  /** Opening a step to change it; its accessible name says what it changes. */
  readonly open?: { readonly name: string; readonly onOpen: () => void } | undefined;
}

/**
 * The set-up steps as one narrow list that is both progress and summary (v27): a numbered dial
 * mark per step, a tick and the chosen value once done, the current one marked; done steps open
 * to be changed.
 */
export function StepList({ label, steps, doneWord, tick }: {
  readonly label: string;
  readonly steps: readonly StepItem[];
  /** Said to a screen reader for the tick. */
  readonly doneWord: string;
  readonly tick: string;
}) {
  return (
    <nav className="step-list" aria-label={label}>
      <ol>
        {steps.map((step, at) => {
          const mark = <span className="n" aria-hidden="true">{step.state === 'done' ? tick : at + 1}</span>;
          const body = <>{mark}<span className="t">{step.title}{step.state === 'done' ? <span className="sr-only">{doneWord}</span> : null}</span>{step.line === null || step.line === '' ? null : <span className="s"><Truncate text={step.line} /></span>}</>;
          return (
            <li key={step.id} data-state={step.state} aria-current={step.state === 'current' ? 'step' : undefined}>
              {step.open === undefined ? <div className="step-item">{body}</div> : <button type="button" className="step-item" aria-label={step.open.name} onClick={step.open.onOpen}>{body}</button>}
            </li>
          );
        })}
      </ol>
    </nav>
  );
}
