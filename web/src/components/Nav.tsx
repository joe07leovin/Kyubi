import type { ReactNode } from 'react';

export interface NavItem {
  readonly id: string;
  readonly label: string;
  readonly href: string;
  readonly icon: ReactNode;
  readonly countDescription?: string | undefined;
  /** A fault open behind this screen: a small red dot on the item, the sentence for screen readers. */
  readonly fault?: string | undefined;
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
      {/* No number in the rail (owner 2026-11-22): how many wait is said to screen readers here
          and shown on the screen itself, never on or beside the icon. */}
      <span className="rail-label">{item.label}</span>
      {item.fault === undefined ? null : <><span className="rail-dot" aria-hidden="true" /><span className="sr-only">{item.fault}</span></>}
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
