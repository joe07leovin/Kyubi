import type { ReactNode } from 'react';

/** A window cut into the dial, like the date window of a NOMOS watch (owner 2026-11-25): one depth
 * level down from what holds it, a thin inner edge at the top, never a layer floating above. The
 * map's inline picker and its payload panel are apertures; the tokens are --aperture-*. */
export function Aperture({ element = 'div', label, className, children }: {
  readonly element?: 'div' | 'aside';
  /** Names the window for a screen reader (an aside needs one). */
  readonly label?: string | undefined;
  readonly className?: string | undefined;
  readonly children: ReactNode;
}) {
  const name = className === undefined ? 'aperture' : `aperture ${className}`;
  return element === 'aside'
    ? <aside className={name} aria-label={label}>{children}</aside>
    : <div className={name} aria-label={label}>{children}</div>;
}
