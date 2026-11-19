import type { ReactNode } from 'react';
export function ListDetail({ variant, list, detail }: { readonly variant: 'list' | 'overview'; readonly list: ReactNode; readonly detail: ReactNode }) {
  return <div className={`list-detail list-detail-${variant}`}><div className="column">{list}</div><div className="column">{detail}</div></div>;
}
