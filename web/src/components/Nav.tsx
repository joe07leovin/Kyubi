import type { ReactNode } from 'react';

export interface NavItem {
  readonly id: string;
  readonly label: string;
  readonly href: string;
  readonly icon: ReactNode;
}

/** The left rail: one link per declared screen, the current one marked. */
export function Nav({ label, items, current, end }: { readonly label: string; readonly items: readonly NavItem[]; readonly current: string; readonly end: readonly NavItem[] }) {
  const link = (item: NavItem) => (
    <a key={item.id} href={item.href} aria-current={item.id === current ? 'page' : undefined}>
      {item.icon}
      {item.label}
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
