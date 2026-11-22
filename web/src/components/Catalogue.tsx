// One catalogue for every list of packs a person picks from: schemas, and adapters in the first
// run, set-up › Sources and Outputs, and Settings › Packages (owner 2026-11-22). Up to three
// suggested cards on top, ranked by data; a search box and filter chips from the packs' own
// categories, with counts; a compact list (icon, name, one line, chevron) that the keyboard
// walks with ↑↓ and Enter and that renders one window of rows at a time, so a thousand packs
// stay fast; the picked one's details on the right.
import { useMemo, useState, type KeyboardEvent, type ReactNode, type WheelEvent } from 'react';
import { en } from '../strings/en';
import { AdapterCards } from './AdapterCards';
import { AdapterIcon } from './AdapterIcon';
import { Icon } from './Icon';

const t = en.catalogue;

/** Never more than this many suggested cards (owner 2026-11-22). */
export const SUGGESTED = 3;

export interface CatalogueItem {
  readonly id: string;
  readonly title: string;
  /** One line: what it is for. */
  readonly line: string;
  readonly icon?: readonly string[] | null | undefined;
  /** The pack's own category (data): the filter chips. */
  readonly category: string;
  /** Version and installed state, or recommended; one short line. */
  readonly badge?: string | undefined;
  /** Rank among the suggestions from data (lower first); null when not suggested. */
  readonly suggested: number | null;
  /** Words the search also finds it by (tags). */
  readonly words?: readonly string[] | undefined;
}

export function Catalogue({ id, label, items, size, selected, chosen, onPick, detail }: {
  /** Unique per screen: names the search field and the list. */
  readonly id: string;
  readonly label: string;
  readonly items: readonly CatalogueItem[];
  /** Rows shown at once: the screens' page size (screens.toml `page_items`). */
  readonly size: number;
  /** The one shown on the right. */
  readonly selected: string | null;
  /** When given, each item is ticked on or off (any number); else one is picked. */
  readonly chosen?: ReadonlySet<string> | undefined;
  readonly onPick: (id: string) => void;
  /** The picked item's details, shown on the right. */
  readonly detail: (item: CatalogueItem) => ReactNode;
}) {
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState<string | null>(null);
  const suggested = useMemo(() => items.filter((i) => i.suggested !== null).toSorted((a, b) => (a.suggested ?? 0) - (b.suggested ?? 0)).slice(0, SUGGESTED), [items]);
  const counts = useMemo(() => {
    const out = new Map<string, number>();
    for (const item of items) { out.set(item.category, (out.get(item.category) ?? 0) + 1); }
    return [...out.entries()].toSorted((a, b) => a[0].localeCompare(b[0]));
  }, [items]);
  const words = query.trim().toLowerCase();
  const shown = useMemo(() => items.filter((i) => (category === null || i.category === category)
    && (words === '' || [i.id, i.title, i.line, ...(i.words ?? [])].some((w) => w.toLowerCase().includes(words)))), [items, category, words]);
  const picked = items.find((i) => i.id === selected) ?? null;
  return (
    <div className="catalogue">
      <div className="catalogue-main">
        {suggested.length === 0 ? null : (
          <section aria-label={t.suggested}>
            <h3 className="caption">{t.suggested}</h3>
            <AdapterCards
              label={t.suggested}
              cards={suggested.map((i) => ({ id: i.id, title: i.title, version: '', description: i.line, icon: i.icon }))}
              selected={selected}
              chosen={chosen}
              onPick={onPick}
            />
          </section>
        )}
        <div className="catalogue-find">
          <label className="sr-only" htmlFor={`${id}-search`}>{t.search}</label>
          <input id={`${id}-search`} className="input" type="search" placeholder={t.search} value={query} onChange={(event) => { setQuery(event.target.value); }} />
          <div className="catalogue-chips" role="group" aria-label={t.categories}>
            <button type="button" className="chip" aria-pressed={category === null} onClick={() => { setCategory(null); }}>{t.all(items.length)}</button>
            {counts.map(([name, count]) => <button key={name} type="button" className="chip" aria-pressed={category === name} onClick={() => { setCategory(name); }}>{t.count(name, count)}</button>)}
          </div>
        </div>
        {shown.length === 0 ? <p className="help">{t.none}</p> : <Rows id={id} label={label} items={shown} size={size} selected={selected} chosen={chosen} onPick={onPick} />}
      </div>
      <aside className="catalogue-detail" aria-label={t.details}>
        {picked === null ? <p className="help">{t.pick}</p> : detail(picked)}
      </aside>
    </div>
  );
}

/** The compact list: one window of `size` rows rendered at a time (a thousand packs stay fast,
 * no library); ↑↓, Home, End and the wheel move through it, Enter picks. */
function Rows({ id, label, items, size, selected, chosen, onPick }: {
  readonly id: string;
  readonly label: string;
  readonly items: readonly CatalogueItem[];
  readonly size: number;
  readonly selected: string | null;
  readonly chosen?: ReadonlySet<string> | undefined;
  readonly onPick: (id: string) => void;
}) {
  const [active, setActive] = useState(() => Math.max(0, items.findIndex((i) => i.id === selected)));
  const [first, setFirst] = useState(0);
  const last = items.length - 1;
  const at = Math.min(active, last);
  const rows = Math.max(1, size);
  // The window follows the active row.
  const start = Math.max(0, Math.min(at < first ? at : at >= first + rows ? at - rows + 1 : first, items.length - rows));
  const end = Math.min(items.length, start + rows);
  const move = (to: number) => {
    const next = Math.max(0, Math.min(last, to));
    setActive(next);
    setFirst(next < start ? next : next >= start + rows ? next - rows + 1 : start);
  };
  const keys = (event: KeyboardEvent<HTMLDivElement>) => {
    const item = items[at];
    if (event.key === 'ArrowDown') { event.preventDefault(); move(at + 1); }
    else if (event.key === 'ArrowUp') { event.preventDefault(); move(at - 1); }
    else if (event.key === 'Home') { event.preventDefault(); move(0); }
    else if (event.key === 'End') { event.preventDefault(); move(last); }
    else if (event.key === 'Enter' && item !== undefined) { event.preventDefault(); onPick(item.id); }
  };
  const wheel = (event: WheelEvent<HTMLDivElement>) => {
    const by = Math.sign(event.deltaY);
    if (by !== 0) { const next = Math.max(0, Math.min(items.length - rows, start + by)); setFirst(next); setActive(Math.max(next, Math.min(at, next + rows - 1))); }
  };
  const on = (item: CatalogueItem) => (chosen === undefined ? selected === item.id : chosen.has(item.id));
  return (
    <div className="catalogue-rows">
      <div
        id={`${id}-list`}
        role="listbox"
        aria-label={label}
        aria-multiselectable={chosen !== undefined}
        aria-activedescendant={items[at] === undefined ? undefined : `${id}-row-${items[at].id}`}
        tabIndex={0}
        onKeyDown={keys}
        onWheel={wheel}
      >
        {items.slice(start, end).map((item, offset) => (
          <button
            type="button"
            key={item.id}
            id={`${id}-row-${item.id}`}
            role="option"
            tabIndex={-1}
            aria-selected={on(item)}
            className="catalogue-row"
            data-active={start + offset === at}
            onClick={() => { setActive(start + offset); onPick(item.id); }}
          >
            <span className="pkg-icon"><AdapterIcon paths={item.icon} /></span>
            <span className="catalogue-text"><strong>{item.title}</strong> <span className="help">{item.line}</span></span>
            {item.badge === undefined || item.badge === '' ? null : <small className="caption">{item.badge}</small>}
            <Icon name="chevron-right" />
          </button>
        ))}
      </div>
      {items.length > rows ? <p className="caption" role="status">{t.window(start + 1, end, items.length)}</p> : null}
    </div>
  );
}
