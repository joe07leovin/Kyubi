import type { ReactNode } from 'react';
export interface Fact { readonly label: string; readonly value: ReactNode }
export function DetailList({ rows }: { readonly rows: readonly Fact[] }) {
  return <dl className="facts">{rows.map((row) => <div className="fact-pair" key={row.label}><dt>{row.label}</dt><dd>{row.value}</dd></div>)}</dl>;
}
