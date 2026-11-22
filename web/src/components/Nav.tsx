import { en } from '../strings/en';
import type { ReactNode } from 'react';

export interface NavItem {
  readonly id: string;
  readonly label: string;
  readonly href: string;
  readonly icon: ReactNode;
  readonly count?: number | undefined;
  readonly countDescription?: string | undefined;
  /** `later`: shown so the place is known, marked with `soon`; the screen is not in this version. */
  readonly state: 'ready' | 'later';
  readonly soon?: string | undefined;
}

export interface NavProps {
  readonly label: string;
  readonly items: readonly NavItem[];
  readonly current: string;
  readonly end: readonly NavItem[];
}

/** The left rail, the still frame: one link per declared screen (icon, short label), the current one marked. */
export function Nav({ label, items, current, end }: NavProps) {
  const link = (item: NavItem) => item.state === 'later' ? (
    // Not in this version: shown once, here, marked soon; nothing to open.
    <span key={item.id} className="rail-later" aria-disabled="true">
      {item.icon}
      <span className="rail-label">{item.label}<span className="rail-soon">{item.soon}</span></span>
    </span>
  ) : (
    <a key={item.id} href={item.href} className={`rail-${item.state}`} aria-label={item.label} aria-describedby={item.countDescription === undefined ? undefined : `count-${item.id}`} title={item.countDescription} aria-current={item.id === current ? 'page' : undefined}>
      {item.icon}
      {/* A count is quiet text after the label, never a badge on the icon. */}
      <span className="rail-label">{item.label}{item.count === undefined ? null : <small className="nav-note" aria-hidden="true">{en.count(item.count)}</small>}</span>
      {item.countDescription === undefined ? null : <span id={`count-${item.id}`} className="sr-only">{item.countDescription}</span>}
    </a>
  );
  return (
    <nav className="rail" aria-label={label}>
      {items.map(link)}
      <span className="spacer" />
      {end.map(link)}
    </nav>
  );
}
