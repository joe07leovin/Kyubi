import { useEffect, useRef, type ReactNode } from 'react';
import { Button } from '../../components/Button';
import { useAttention } from '../../app/Faults';
import { en } from '../../strings/en';

const t = en.setup;

/** The one thing on the right: where you are ("3 / 6 · Sources · in"), then the step itself. */
export function StepPage({ title, position, children }: { readonly title: string; readonly position: string; readonly children: ReactNode }) {
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => {
    // A step opened after the page itself takes the focus, so the keyboard lands on it.
    if (document.activeElement?.tagName !== 'H1') {
      heading.current?.focus();
    }
  }, []);
  return (
    <section className="step-page" aria-label={title}>
      <h2 ref={heading} className="step-title caption" tabIndex={-1}>{position}</h2>
      {children}
    </section>
  );
}

/** Back at the left, the one way on at the right, always at the step's foot; the reason a step refuses sits above. */
export function StepFoot({ back, label, disabled, busy = false, problem = null, onGo }: { readonly back: (() => void) | null; readonly label: string; readonly disabled: boolean; readonly busy?: boolean; readonly problem?: string | null; readonly onGo?: () => void }) {
  // While a fault banner shows, its action is the one primary; going on steps back to secondary.
  const attention = useAttention();
  const kind = attention.visible ? 'btn-2' : 'btn';
  const primary = attention.visible ? undefined : true;
  return (
    <>
      {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
      <div className="step-foot">
        {back === null ? <span /> : <button type="button" className="btn-2" onClick={back}>{t.back}</button>}
        {onGo === undefined
          ? <Button type="submit" className={kind} data-primary={primary} disabled={disabled} busy={busy}>{label}</Button>
          : <Button className={kind} data-primary={primary} disabled={disabled} busy={busy} onClick={onGo}>{label}</Button>}
      </div>
    </>
  );
}
