import { Fragment, type ReactNode } from 'react';
import type { Tone } from './StatusBadge';
import { tone } from './State';

export interface Column<T> {
  readonly key: string;
  readonly header: string;
  readonly cell: (row: T) => ReactNode;
  /** Counts and other numbers line up on the right. */
  readonly align?: 'start' | 'end';
  /** A narrow column of controls (the selection's checkboxes). */
  readonly narrow?: boolean;
}

const cellClass = <T,>(c: Column<T>) => [c.align === 'end' ? 'end' : '', c.narrow === true ? 'narrow' : ''].filter((x) => x !== '').join(' ') || undefined;

export interface TableProps<T> {
  readonly density?: 'standard' | 'compact';
  readonly caption: ReactNode;
  readonly columns: readonly Column<T>[];
  readonly rows: readonly T[];
  readonly rowKey: (row: T) => string;
  /** A row that is lost (fault) or old (warn) is washed in that meaning's colour. */
  readonly details?: (row: T) => ReactNode;
  readonly rowTone?: (row: T) => Tone;
  /** Rows under one heading row per group, in the order the groups first appear. */
  readonly group?: TableGroup<T>;
  /** A checkbox per row (and one for all shown) for a bulk action below the table. */
  readonly select?: TableSelect<T>;
}

export interface TableSelect<T> {
  readonly selected: ReadonlySet<string>;
  readonly onChange: (keys: ReadonlySet<string>) => void;
  readonly label: (row: T) => string;
  readonly allLabel: string;
  readonly allowed?: (row: T) => boolean;
}

export interface TableGroup<T> {
  readonly of: (row: T) => string;
  readonly title: (key: string, rows: readonly T[]) => ReactNode;
  /** The group's own actions, at the end of its heading row. */
  readonly actions?: (key: string, rows: readonly T[]) => ReactNode;
  readonly footer?: (key: string) => ReactNode;
}

// The heading row's title spans the first two columns; its actions take the rest.
const TITLE_COLUMNS = 2;

function grouped<T>(rows: readonly T[], of: (row: T) => string): readonly (readonly [string, readonly T[]])[] {
  const groups = new Map<string, T[]>();
  for (const row of rows) {
    const key = of(row);
    const found = groups.get(key);
    if (found === undefined) { groups.set(key, [row]); } else { found.push(row); }
  }
  return [...groups];
}

/** One row per item; each cell is rendered by its column. */
export function Table<T>({ caption, columns: given, rows, rowKey, rowTone, details, group, select, density = 'standard' }: TableProps<T>) {
  const columns: readonly Column<T>[] = select === undefined ? given : [{
    key: 'select',
    header: '',
    narrow: true,
    cell: (row: T) => {
      const key = rowKey(row);
      const on = select.selected.has(key);
      return <input type="checkbox" aria-label={select.label(row)} checked={on} disabled={select.allowed?.(row) === false} onChange={() => { const next = new Set(select.selected); if (on) { next.delete(key); } else { next.add(key); } select.onChange(next); }} />;
    },
  }, ...given];
  const available = rows.filter((row) => select?.allowed?.(row) !== false).map(rowKey);
  const count = available.filter((key) => select?.selected.has(key) === true).length;
  const allOn = available.length > 0 && count === available.length;
  const mixed = count > 0 && !allOn;
  const body = (items: readonly T[]) => items.map((row) => { const detail = details?.(row); return (
    <Fragment key={rowKey(row)}><tr {...tone(rowTone?.(row) === 'ok' ? 'none' : rowTone?.(row))}>
      {columns.map((c) => (
        <td key={c.key} className={cellClass(c)}>
          {c.cell(row)}
        </td>
      ))}
    </tr>{detail === undefined || detail === null ? null : <tr className="detail-row"><td colSpan={columns.length}>{detail}</td></tr>}</Fragment>
  ); });
  const titleSpan = group?.actions === undefined ? columns.length : Math.min(TITLE_COLUMNS, columns.length - 1);
  return (
    <div className="table-wrap">
      <table className={`table-${density}`}>
        <caption className={typeof caption === 'string' ? 'sr-only' : 'caption'}>{caption}</caption>
        <thead>
          <tr>
            {columns.map((c) => (
              <th key={c.key} scope="col" className={cellClass(c)}>
                {c.key === 'select' && select !== undefined ? <input type="checkbox" aria-label={select.allLabel} checked={allOn} disabled={available.length === 0}
                  ref={(box) => { if (box !== null) { box.indeterminate = mixed; } }}
                  onChange={() => {
                    const next = new Set(select.selected);
                    for (const key of available) {
                      if (allOn) { next.delete(key); } else { next.add(key); }
                    }
                    select.onChange(next);
                  }} /> : c.header}
              </th>
            ))}
          </tr>
        </thead>
        {group === undefined ? <tbody>{body(rows)}</tbody> : grouped(rows, group.of).map(([key, items]) => {
          const footer = group.footer?.(key);
          return (
          <tbody key={key}>
            <tr className="group-row">
              <th scope="rowgroup" colSpan={titleSpan}>{group.title(key, items)}</th>
              {group.actions === undefined ? null : <td colSpan={columns.length - titleSpan}>{group.actions(key, items)}</td>}
            </tr>
            {body(items)}
            {footer == null ? null : <tr><td colSpan={columns.length}>{footer}</td></tr>}
          </tbody>
          );
        })}
      </table>
    </div>
  );
}
