import { useEffect, useRef, type ReactNode } from 'react';
import { en } from '../../strings/en';

const t = en.setup;

/** The one thing on the right: the step's title, what it asks, why on demand, its body. */
export function StepPage({ title, guide, reason, children }: { readonly title: string; readonly guide?: string | undefined; readonly reason?: string | undefined; readonly children: ReactNode }) {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    // A step opened after the page itself takes the focus, so the keyboard lands on it.
    if (document.activeElement?.tagName !== 'H1') {
      heading.current?.focus();
    }
  }, []);
  return (
    <section className="step-page" aria-label={title}>
      <h2 ref={heading} className="step-title" tabIndex={-1}>{title}</h2>
      {guide === undefined ? null : <p>{guide}</p>}
      {reason === undefined ? null : (
        <details>
          <summary>{t.why}</summary>
          <p className="help">{reason}</p>
        </details>
      )}
      {children}
    </section>
  );
}

/** Back and the one Continue, always at the step's bottom right; the reason a step refuses sits above. */
export function StepFoot({ back, label, disabled, problem = null, onGo }: { readonly back: (() => void) | null; readonly label: string; readonly disabled: boolean; readonly problem?: string | null; readonly onGo?: () => void }) {
  return (
    <>
      {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
      <div className="step-foot">
        {back === null ? null : <button type="button" className="btn-2" onClick={back}>{t.back}</button>}
        {onGo === undefined
          ? <button type="submit" className="btn" data-primary disabled={disabled}>{label}</button>
          : <button type="button" className="btn" data-primary disabled={disabled} onClick={onGo}>{label}</button>}
      </div>
    </>
  );
}
