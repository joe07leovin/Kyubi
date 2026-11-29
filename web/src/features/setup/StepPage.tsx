import { useEffect, useRef, type ReactNode } from 'react';
import { Button } from '../../components/Button';
import { en } from '../../strings/en';

const t = en.setup;

/** The step itself. Its heading is for screen readers (the step chip already says it) unless
 * `shown`, where it says something the chips do not (the sign step: ready to start). */
export function StepPage({ title, headingText, shown, children }: { readonly title: string; readonly headingText: string; readonly shown: boolean; readonly children: ReactNode }) {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    // A step opened after the page itself takes the focus, so the keyboard lands on it.
    if (document.activeElement?.tagName !== 'H1') {
      heading.current?.focus();
    }
  }, []);
  return (
    <section className="step-page" aria-label={title}>
      <h2 ref={heading} className={shown ? 'step-title' : 'sr-only'} tabIndex={-1}>{headingText}</h2>
      {children}
    </section>
  );
}

/** Back at the left, the one way on at the right, always at the step's foot; the reason a step refuses sits above. */
export function StepFoot({ back, label, disabled, busy = false, problem = null, onGo }: { readonly back: (() => void) | null; readonly label: string; readonly disabled: boolean; readonly busy?: boolean; readonly problem?: string | null; readonly onGo?: () => void }) {
  return (
    <>
      {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
      <div className="step-foot">
        {back === null ? <span /> : <button type="button" className="btn-2" onClick={back}>{t.back}</button>}
        {onGo === undefined
          ? <Button type="submit" className="btn" data-primary disabled={disabled} busy={busy}>{label}</Button>
          : <Button className="btn" data-primary disabled={disabled} busy={busy} onClick={onGo}>{label}</Button>}
      </div>
    </>
  );
}
