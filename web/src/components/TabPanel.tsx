// TabPanel (docs/designs/kyubi-ui-components.md, owner 2026-11-23): a screen's tab bar and the
// open tab's body. It alone owns the space between them: --space-4 (24px), on every tabbed screen.
import { createContext, useContext, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { ViewTabs, type Tab } from './ViewTabs';

export const PageTabsHost = createContext<HTMLDivElement | null>(null);

export function TabPanel<T extends string>({ placement, label, tabs, selected, onSelect, children }: {
  readonly placement?: 'page';
  readonly label: string;
  readonly tabs: readonly Tab<T>[];
  readonly selected: T;
  readonly onSelect: (id: T) => void;
  readonly children: ReactNode;
}) {
  const host = useContext(PageTabsHost);
  const buttons = <ViewTabs label={label} tabs={tabs} selected={selected} onSelect={onSelect} />;
  return (
    <div className="tab-panel">
      {placement === 'page' && host !== null ? createPortal(buttons, host) : buttons}
      <div className="tab-body">{children}</div>
    </div>
  );
}
