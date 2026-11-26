import type { ReactNode } from 'react';
import { Truncate } from './Truncate';
export interface Fact { readonly label: string; readonly value: ReactNode }
/** Label and value rows; a row with no value yet is left out, never shown as a placeholder. */
export function DetailList({ rows, truncateLabels = false }: { readonly rows: readonly Fact[]; readonly truncateLabels?: boolean }) {
  return <dl className="facts">{rows.filter((row) => row.value !== null && row.value !== undefined && row.value !== '').map((row) => <div className="fact-pair" key={row.label}><dt>{truncateLabels ? <Truncate text={row.label} /> : row.label}</dt><dd>{row.value}</dd></div>)}</dl>;
}
