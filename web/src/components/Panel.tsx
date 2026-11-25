import type { ReactNode } from 'react';
import { Truncate } from './Truncate';

export interface PanelProps {
  readonly title: string;
  readonly sub?: string | undefined;
  readonly actions?: ReactNode;
  readonly children: ReactNode;
}

/** One titled plate; its children are the content. */
export function Panel({ title, sub, actions, children }: PanelProps) {
  return (
    <section className="panel" aria-label={title}>
      <header className="panel-head">
        <div className="panel-title">
          <h2 className="h3"><Truncate text={title} /></h2>
          {sub === undefined ? null : <p className="help">{sub}</p>}
        </div>
        {actions}
      </header>
      {children}
    </section>
  );
}
