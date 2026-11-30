import { useId, type ReactNode } from 'react';
import { Icon } from './Icon';
import { Truncate } from './Truncate';

/** A panel the viewer can fold to its title row: whether it is folded now, and the change. */
export interface PanelFold { readonly folded: boolean; readonly onFold: (folded: boolean) => void }

export interface PanelProps {
  readonly title: string;
  readonly sub?: string | undefined;
  readonly actions?: ReactNode;
  /** Present when the viewer may fold the panel: folded, only the title row shows. */
  readonly fold?: PanelFold | undefined;
  readonly children: ReactNode;
}

export function Panel({ title, sub, actions, fold, children }: PanelProps) {
  const body = useId();
  if (fold === undefined) {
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
  const open = !fold.folded;
  return (
    <section className="panel" aria-label={title} data-folded={open ? undefined : true}>
      <header className="panel-head">
        <div className="panel-title">
          <h2 className="h3"><button type="button" className="panel-fold" aria-expanded={open} aria-controls={body} onClick={() => { fold.onFold(open); }}><Icon name={open ? 'chevron-down' : 'chevron-right'} /><Truncate text={title} /></button></h2>
          {sub === undefined ? null : <p className="help">{sub}</p>}
        </div>
        {open ? actions : null}
      </header>
      <div id={body} className="panel-fold-body" hidden={!open}>{children}</div>
    </section>
  );
}
