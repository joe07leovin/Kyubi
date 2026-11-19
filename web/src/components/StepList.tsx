import type { ReactNode } from 'react';

export type StepState = 'done' | 'current' | 'later';

export interface StepItem {
  readonly id: string;
  readonly title: string;
  readonly state: StepState;
  /** Done: what was chosen. Current: what is missing next. Later: nothing. */
  readonly line: string | null;
  /** Opening a done step to change it; its accessible name says what it changes. */
  readonly open?: { readonly name: string; readonly onOpen: () => void } | undefined;
}

/**
 * The set-up steps as one narrow list that is both progress and summary: a done step shows its
 * tick and chosen value on one line and opens to be changed, the current one is marked with what
 * it still needs, later ones are plain. Actions that leave the steps sit at its foot.
 */
export function StepList({ label, steps, doneWord, tick, foot }: {
  readonly label: string;
  readonly steps: readonly StepItem[];
  /** Said to a screen reader for the tick. */
  readonly doneWord: string;
  readonly tick: string;
  readonly foot: ReactNode;
}) {
  return (
    <nav className="step-list" aria-label={label}>
      <ol>
        {steps.map((step, at) => {
          const mark = step.state === 'done' ? <span className="n" aria-hidden="true">{tick}</span> : <span className="n" aria-hidden="true">{at + 1}</span>;
          const body = <>{mark}<span className="t">{step.title}{step.state === 'done' ? <span className="sr-only">{doneWord}</span> : null}</span>{step.line === null ? null : <span className="s">{step.line}</span>}</>;
          return (
            <li key={step.id} data-state={step.state} aria-current={step.state === 'current' ? 'step' : undefined}>
              {step.open === undefined ? <div className="step-item">{body}</div> : <button type="button" className="step-item" aria-label={step.open.name} onClick={step.open.onOpen}>{body}</button>}
            </li>
          );
        })}
      </ol>
      <div className="step-list-foot">{foot}</div>
    </nav>
  );
}
