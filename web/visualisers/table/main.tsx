// Latest: the newest value of each signal in the view, its unit and its age, sortable by any
// column. Stale or uncertain values say so; nothing is shown as live that is not.
import { StrictMode, useEffect, useState } from 'react';
import { createRoot } from 'react-dom/client';
import type { ReadingView } from '../../src/api/types';
import { connect, type Data } from '../shared/guest';
import { words } from '../shared/words';
import '../shared/guest.css';
import './table.css';

type Column = 'signal' | 'value' | 'age';

const SECOND = 1000;
const MINUTE_S = 60;
const HOUR_S = 3600;
const SECONDS_SHOWN = 120;
const MINUTES_SHOWN = 7200;

function age(ms: number): string {
  const s = Math.max(0, Math.round(ms / SECOND));
  return s < SECONDS_SHOWN ? `${String(s)} s` : s < MINUTES_SHOWN ? `${String(Math.round(s / MINUTE_S))} min` : `${String(Math.round(s / HOUR_S))} h`;
}

export function sorted(rows: readonly ReadingView[], by: Column, down: boolean): ReadingView[] {
  const key = (r: ReadingView): string | number => by === 'signal' ? (r.meaning ?? r.point) : by === 'value' ? Number(r.value ?? Number.NaN) : -(r.at_ms ?? 0);
  const out = [...rows].sort((a, b) => {
    const [x, y] = [key(a), key(b)];
    if (typeof x === 'number' && typeof y === 'number') { return (Number.isNaN(x) ? 1 : 0) - (Number.isNaN(y) ? 1 : 0) || x - y; }
    return String(x).localeCompare(String(y));
  });
  return down ? out.reverse() : out;
}

export function Table() {
  const [data, setData] = useState<Data | null>(null);
  const [by, setBy] = useState<Column>('signal');
  const [down, setDown] = useState(false);
  useEffect(() => { connect(['latest_table'], setData, () => { setData(null); }); }, []);
  if (data === null) { return <p className="empty">{words.waiting}</p>; }
  const rows = sorted(data.readings, by, down);
  if (rows.length === 0) { return <p className="empty">{words.noReadings}</p>; }
  const head = (column: Column, numeric = false) => (
    <th className={numeric ? 'r' : undefined} aria-sort={by === column ? (down ? 'descending' : 'ascending') : 'none'}>
      <button type="button" onClick={() => { setDown(by === column ? !down : false); setBy(column); }}>{words.columns[column]}{by === column ? (down ? words.sortedDown : words.sortedUp) : null}</button>
    </th>
  );
  return (
    <table>
      <caption className="sr-only">{words.table}</caption>
      <thead><tr>{head('signal')}{head('value', true)}{head('age', true)}</tr></thead>
      <tbody>
        {rows.map((r) => (
          <tr key={`${r.source ?? ''} ${r.address ?? r.point}`}>
            <td>{r.meaning ?? r.point}</td>
            <td className="r">{r.gap === null ? <>{r.value} <small>{r.unit}</small></> : <span className="gap">{words.gap(r.gap.cause)}</span>}</td>
            <td className={`r${r.quality !== null && r.quality !== 'good' ? ' uncertain' : ''}`}>{r.at_ms === null ? null : age(data.now_ms - r.at_ms)}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

const root = document.getElementById('root');
if (root !== null) { createRoot(root).render(<StrictMode><Table /></StrictMode>); }
