import type { ReactNode } from 'react';
import type { Tone } from './StatusBadge';

export interface Column<T> {
  readonly key: string;
  readonly header: string;
  readonly cell: (row: T) => ReactNode;
  /** Counts and other numbers line up on the right. */
  readonly align?: 'start' | 'end';
}

export interface TableProps<T> {
  readonly caption: ReactNode;
  readonly columns: readonly Column<T>[];
  readonly rows: readonly T[];
  readonly rowKey: (row: T) => string;
  /** A row that is lost (fault) or old (warn) is washed in that meaning's colour. */
  readonly rowTone?: (row: T) => Tone;
}

/** One row per item; each cell is rendered by its column. */
export function Table<T>({ caption, columns, rows, rowKey, rowTone }: TableProps<T>) {
  return (
    <div className="table-wrap">
      <table>
        <caption className="caption">{caption}</caption>
        <thead>
          <tr>
            {columns.map((c) => (
              <th key={c.key} scope="col" className={c.align === 'end' ? 'end' : undefined}>
                {c.header}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={rowKey(row)} className={`row-${rowTone?.(row) ?? 'none'}`}>
              {columns.map((c) => (
                <td key={c.key} className={c.align === 'end' ? 'end' : undefined}>
                  {c.cell(row)}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
