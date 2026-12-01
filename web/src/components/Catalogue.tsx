import { Truncate } from './Truncate';
// One catalogue for every list of packs a person picks from: schemas, and adapters in the first
// run, set-up › Sources and Outputs, and Settings › Packages (owner 2026-11-22). Up to three
// suggested cards on top, ranked by data; a search box and filter chips from the packs' own
// categories, with counts; adapters with an action (Add) as a grid of cards, everything else a
// compact list (icon, name, one line, chevron) that the keyboard
// walks with ↑↓ and Enter and that renders one window of rows at a time, so a thousand packs
// stay fast; the picked one's details on the right.
import { Button } from './Button';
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

/** A row's own action (Sources: Add; installing: Install): rows then carry it and nothing is
 * ticked or picked. */
export interface CatalogueAction {
  readonly selection?: { checked: (id: string) => boolean | null; toggle: (id: string) => void };
  readonly label: (item: CatalogueItem) => string;
  readonly run: (id: string) => void;
  /** No action while one runs. */
  readonly busy?: boolean | undefined;
  /** The row whose action runs now: its button shows it is busy. */
  readonly running?: string | null | undefined;
  /** The card whose action opened a panel, and that panel: drawn right after the card, across
   * the grid's width, so the form opens where the person clicked. */
  readonly open?: { readonly id: string; readonly panel: ReactNode } | null | undefined;
}

export function Catalogue({ id, label, items, size, selected, chosen, onPick, detail, action, below, last, grid = false, grouped = false }: {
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
  /** The picked item's details, shown on the right only once one is picked. */
  readonly detail?: ((item: CatalogueItem) => ReactNode) | undefined;
  /** Each row's own action instead of picking or ticking. */
  readonly action?: CatalogueAction | undefined;
  /** What the screen shows under the list, in the same column (the schema's levels and types). */
  readonly below?: ReactNode;
  /** One more card at the end of a grid (an upload), shown whatever the search. */
  readonly last?: ReactNode;
  /** Picked from a grid of cards, as adapters are added (owner 2026-11-23: schemas too); the
   * recommended one carries its tag instead of a separate suggestion. */
  readonly grid?: boolean;
  readonly grouped?: boolean;
}) {
  const [query, setQuery] = useState('');
  const [category, setCategory] = useState<string | null>(null);
  const suggested = useMemo(() => (grid ? [] : items).filter((i) => i.suggested !== null).toSorted((a, b) => (a.suggested ?? 0) - (b.suggested ?? 0)).slice(0, SUGGESTED), [items, grid]);
  const counts = useMemo(() => {
    const out = new Map<string, number>();
    for (const item of items) { out.set(item.category, (out.get(item.category) ?? 0) + 1); }
    return [...out.entries()].toSorted((a, b) => a[0].localeCompare(b[0]));
  }, [items]);
  const words = query.trim().toLowerCase();
  // A suggestion is shown once: above, not again in the list, until a search or a chip asks for all.
  const above = useMemo(() => new Set(suggested.map((i) => i.id)), [suggested]);
  const shown = useMemo(() => items.filter((i) => (category === null || i.category === category)
    && (words === '' || [i.id, i.title, i.line, i.category, ...(i.words ?? [])].some((w) => w.toLowerCase().includes(words)))
    && (words !== '' || category !== null || !above.has(i.id))), [items, category, words, above]);
  const picked = detail === undefined ? null : items.find((i) => i.id === selected) ?? null;
  return (
    <div className="catalogue" data-detail={picked !== null}>
      <div className="catalogue-main">
        {suggested.length === 0 || words !== '' || category !== null ? null : (
          <section aria-label={t.suggested}>
            <h3 className="caption">{t.suggested}</h3>
            {action === undefined ? (
              <AdapterCards
                label={t.suggested}
                cards={suggested.map((i) => ({ id: i.id, title: i.title, version: i.badge ?? '', description: i.line, icon: i.icon }))}
                selected={selected}
                chosen={chosen}
                onPick={onPick}
              />
            ) : (
              <ActionRows label={t.suggested} items={suggested} size={SUGGESTED} action={action} details={grouped} />
            )}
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
        {shown.length === 0 && (!grid || last === undefined) ? (above.size === 0 || words !== '' || category !== null ? <p className="help">{t.none}</p> : null)
          : action === undefined
            ? (grid ? <PickGrid label={label} items={shown} selected={selected} onPick={onPick} last={last} />
              : <Rows id={id} label={label} items={shown} size={size} selected={selected} chosen={chosen} onPick={onPick} />)
            : grouped ? counts.map(([name]) => {
              const members = shown.filter((item) => item.category === name);
              return members.length > 0 ? <section aria-label={name} key={name}><h3 className="caption">{name}</h3>
                <ActionRows label={name} items={members} size={size} action={action} details /></section> : null;
            }) : <ActionRows label={label} items={shown} size={size} action={action} />}
        {below}
      </div>
      {/* The details appear once one is picked; until then the list has the full width. */}
      {picked === null || detail === undefined ? null : (
        <aside className="catalogue-detail" aria-label={t.details}>{detail(picked)}</aside>
      )}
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
            {chosen === undefined ? null : <span className="tick" data-on={on(item)} aria-hidden="true">{on(item) ? <Icon name="check" /> : null}</span>}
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

/** Cards to pick one from (schemas): the same card as an adapter's, the picked one tinted, its
 * tag (Recommended, In use) under its line. */
function PickGrid({ label, items, selected, onPick, last }: {
  readonly label: string;
  readonly items: readonly CatalogueItem[];
  readonly selected: string | null;
  readonly onPick: (id: string) => void;
  readonly last?: ReactNode;
}) {
  return (
    <ul className="pkgs adapter-grid" aria-label={label}>
      {items.map((item) => (
        <li key={item.id}>
          <button type="button" className="pkg" aria-pressed={item.id === selected} onClick={() => { onPick(item.id); }}>
            <span className="pkg-icon"><AdapterIcon paths={item.icon} /></span>
            <span className="pkg-top"><span className="pkg-title">{item.title}</span></span>
            <span className="pkg-text">{item.line}</span>
            {item.badge === undefined || item.badge === '' ? null : <span className="pkg-tags"><span>{item.badge}</span></span>}
          </button>
        </li>
      ))}
      {last === undefined ? null : <li>{last}</li>}
    </ul>
  );
}

/** The category tags of a card (pack data). */
function Tags({ words }: { readonly words?: readonly string[] | undefined }) {
  return words === undefined || words.length === 0 ? null : <span className="pkg-tags">{words.map((w) => <span key={w}>{w}</span>)}</span>;
}

/** Cards with their own action (Add): a grid (owner 2026-11-22: as in v27), icon, title, one
 * line, category tags and the action; one window of `size` cards at a time, each card's button
 * reached with Tab, the window moved with the links below. */
function ActionRows({ label, items, size, action, details = false }: {
  readonly label: string;
  readonly items: readonly CatalogueItem[];
  readonly size: number;
  readonly action: CatalogueAction;
  readonly details?: boolean;
}) {
  const rows = Math.max(1, size);
  const [first, setFirst] = useState(0);
  const start = Math.max(0, Math.min(first, items.length - rows));
  const end = Math.min(items.length, start + rows);
  const wheel = (event: WheelEvent<HTMLUListElement>) => {
    const by = Math.sign(event.deltaY);
    if (by !== 0) { setFirst(Math.max(0, Math.min(items.length - rows, start + by))); }
  };
  return (
    <div className="catalogue-rows">
      <ul className="pkgs adapter-grid" aria-label={label} onWheel={wheel}>
        {items.slice(start, end).flatMap((item) => [
          <li key={item.id} className="pkg pkg-act">
            <span className="pkg-icon"><AdapterIcon paths={item.icon} /></span>
            <span className="pkg-top"><span className="pkg-title"><Truncate text={item.title} /></span>{details || !item.badge ? null : <small>{item.badge}</small>}</span>
            {details ? null : <span className="pkg-text" title={item.line}>{/\s/u.test(item.line.trim()) ? item.line : <Truncate text={item.line} />}</span>}
            {details ? <details><summary>{en.setup.setupDetails}</summary><p>{item.line}</p><small>{item.badge}</small><Tags words={item.words} /></details> : <Tags words={item.words} />}
            {typeof action.selection?.checked(item.id) === 'boolean' && <label>
              <input type="checkbox" checked={action.selection.checked(item.id) === true} disabled={action.busy}
                aria-label={en.setup.selectAdapter(item.title)} onChange={() => { action.selection?.toggle(item.id); }} /> {en.setup.select}
            </label>}
            <Button className="btn-2" busy={action.busy === true && action.running === item.id} disabled={action.busy === true} aria-expanded={action.open?.id === item.id} aria-label={`${action.label(item)} ${item.title}`} onClick={() => { action.run(item.id); }}>{action.label(item)}</Button>
          </li>,
          action.open?.id === item.id ? <li key={`${item.id}-open`} className="pkg-open">{action.open.panel}</li> : null,
        ])}
      </ul>
      {items.length > rows ? (
        <p className="caption catalogue-window" role="status">
          <button type="button" className="linkish" disabled={start === 0} onClick={() => { setFirst(Math.max(0, start - rows)); }}>{t.earlier}</button>
          {' '}{t.window(start + 1, end, items.length)}{' '}
          <button type="button" className="linkish" disabled={end >= items.length} onClick={() => { setFirst(start + rows); }}>{t.later}</button>
        </p>
      ) : null}
    </div>
  );
}
