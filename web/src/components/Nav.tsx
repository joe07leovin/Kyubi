import type { ReactNode } from 'react';

export interface NavItem {
  readonly id: string;
  readonly label: string;
  readonly href: string;
  readonly icon: ReactNode;
  readonly count?: number | undefined;
  readonly countDescription?: string | undefined;
  /** `later`: shown so the place is known, but the screen is not in this version. */
  readonly state: 'ready' | 'later';
}

export interface NavProps {
  readonly label: string;
  readonly items: readonly NavItem[];
  readonly current: string;
  readonly end: readonly NavItem[];
  /** Controls at the foot of the rail, such as logging out. */
  readonly children?: ReactNode;
}

/** The left rail: one link per declared screen, the current one marked. */
export function Nav({ label, items, current, end, children }: NavProps) {
  const link = (item: NavItem) => (
    <a key={item.id} href={item.href} className={`rail-${item.state}`} aria-label={item.label} aria-describedby={item.countDescription === undefined ? undefined : `count-${item.id}`} title={item.countDescription} aria-current={item.id === current ? 'page' : undefined}>
      {item.icon}
      {item.label}{item.count === undefined ? null : <span className="nav-count" aria-hidden="true">{item.count}</span>}
      {item.countDescription === undefined ? null : <span id={`count-${item.id}`} className="sr-only">{item.countDescription}</span>}
    </a>
  );
  return (
    <nav className="rail" aria-label={label}>
      {items.map(link)}
      <span className="spacer" />
      {children}
      {end.map(link)}
    </nav>
  );
}
