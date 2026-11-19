import type { ReactNode } from 'react';
import type { StepState } from './StepList';

export interface ProgressItem {
  readonly id: string;
  readonly title: string;
  readonly state: StepState;
  /** The state in one word: Done, Now, or nothing. */
  readonly word: string | null;
  /** One line under the title: what was chosen, or what is missing next. */
  readonly hint: string | null;
}

/** V26's "so far" side panel: every step with its state and one line, then the blocks below. */
export function StepProgress({ title, steps, children }: { readonly title: string; readonly steps: readonly ProgressItem[]; readonly children: ReactNode }) {
  return (
    <aside className="step-progress" aria-label={title}>
      <h2 className="h3">{title}</h2>
      <ol className="progress-steps">
        {steps.map((step, at) => (
          <li key={step.id} data-state={step.state}>
            <span className="n" aria-hidden="true">{at + 1}</span>
            <span className="t">{step.title}</span>
            <span className="caption">{step.word}</span>
            {step.hint === null ? null : <span className="s">{step.hint}</span>}
          </li>
        ))}
      </ol>
      {children}
    </aside>
  );
}
