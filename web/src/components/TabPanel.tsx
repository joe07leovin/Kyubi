// TabPanel (docs/designs/kyubi-ui-components.md, owner 2026-11-23): a screen's tab bar and the
// open tab's body. It alone owns the space between them: --space-4 (24px), on every tabbed screen.
import type { ReactNode } from 'react';
import { ViewTabs, type Tab } from './ViewTabs';

export function TabPanel<T extends string>({ label, tabs, selected, onSelect, children }: {
  readonly label: string;
  readonly tabs: readonly Tab<T>[];
  readonly selected: T;
  readonly onSelect: (id: T) => void;
  readonly children: ReactNode;
}) {
  return (
    <div className="tab-panel">
      <ViewTabs label={label} tabs={tabs} selected={selected} onSelect={onSelect} />
      <div className="tab-body">{children}</div>
    </div>
  );
}
