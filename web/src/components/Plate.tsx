import { useId, type ReactNode } from 'react';

/** A titled region of a set-up step as a panel plate (owner 2026-11-23: panel ground, edge-2,
 * radius 8, padding 24): its title in the section type, everything inside on the plate's own edge. */
export function Plate({ title, action, children, className }: {
  readonly title: string;
  /** A quiet action on the title's row (Reset). */
  readonly action?: ReactNode;
  readonly children: ReactNode;
  readonly className?: string;
}) {
  const id = useId();
  return (
    <section className={className === undefined ? 'plate' : `plate ${className}`} aria-labelledby={id}>
      {action === undefined ? <h3 id={id} className="plate-title">{title}</h3> : (
        <div className="region-head"><h3 id={id} className="plate-title">{title}</h3>{action}</div>
      )}
      {children}
    </section>
  );
}
