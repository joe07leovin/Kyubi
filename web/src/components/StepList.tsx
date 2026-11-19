import type { ReactNode } from 'react';

export type StepState = 'done' | 'current' | 'later';

export interface StepItem {
  readonly id: string;
  readonly title: string;
  readonly state: StepState;
  /** What was chosen (done) or what it waits for (later). */
  readonly summary: string | null;
  /** Going back to a done step; absent when it cannot be changed. */
  readonly change?: { readonly label: string; readonly name: string; readonly onChange: () => void } | undefined;
}

/** V26's numbered steps: done ones summarised with Change, the current one open with its body. */
export function StepList({ label, steps, children }: { readonly label: string; readonly steps: readonly StepItem[]; readonly children: ReactNode }) {
  return (
    <ol className="steps" aria-label={label}>
      {steps.map((step, at) => (
        <li key={step.id} className="step" data-state={step.state} aria-current={step.state === 'current' ? 'step' : undefined}>
          <p className="step-num" aria-hidden="true">{at + 1}</p>
          <div className="step-main">
            <div className="step-top">
              <h2 className="h3">{step.title}</h2>
              {step.summary === null ? null : <span className="step-summary">{step.summary}</span>}
              {step.change === undefined ? null : <button type="button" className="linkish" aria-label={step.change.name} onClick={step.change.onChange}>{step.change.label}</button>}
            </div>
            {step.state === 'current' ? <div className="step-body">{children}</div> : null}
          </div>
        </li>
      ))}
    </ol>
  );
}
