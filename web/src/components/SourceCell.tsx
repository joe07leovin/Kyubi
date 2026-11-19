import type { ReactNode } from 'react';
export function SourceCell({ name, detail, children, icon }: { readonly name: ReactNode; readonly detail: string; readonly icon?: ReactNode; readonly children?: ReactNode }) {
  return <span className="stack"><span className="item-name">{icon}{name}</span><span className="help">{detail}</span>{children}</span>;
}
