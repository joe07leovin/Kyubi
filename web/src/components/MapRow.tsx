import type { KeyboardEvent, ReactNode } from 'react';
import { tone } from './State';

/** The words one map row shows; strings come from the screen's strings. */
export interface MapRowWords {
  readonly needed: string;
  readonly yours: string;
  /** Before an example value ("e.g."). */
  readonly eg: string;
  readonly guess: string;
}

/** One line of a map as a read-only sentence (docs/designs/site-out-map.md): the field in words
 * with its technical name small and mono, an arrow, what fills it in words, the example value the
 * engine gave. Tinted only while undecided (a guess, with its reason); selected in the selection
 * tone. It opens its picker inline under itself, rows below move down. A row without onToggle
 * is read-only (a topic level the template always carries). */
export function MapRow({ id, label, tech, fill, nothing, example, needed = false, yours = false, guess = null, note = null, selected = false, open = false, arrow = 'in', words, onToggle, children }: {
  /** The field's name, for the page (data attribute) and the picker's id. */
  readonly id: string;
  readonly label: string;
  readonly tech?: string | null | undefined;
  /** What fills the field, in words; null sends nothing in it. */
  readonly fill: string | null;
  readonly nothing: string;
  readonly example?: string | null | undefined;
  readonly needed?: boolean;
  readonly yours?: boolean;
  /** Why Kyubi's proposal is a guess to confirm; null when it is decided. */
  readonly guess?: string | null;
  /** A plain fact under the row, untinted (why a name carries a suffix). */
  readonly note?: string | null;
  readonly selected?: boolean;
  readonly open?: boolean;
  /** `in`: the field takes the fill (an output); `out`: the field gives it (a source). */
  readonly arrow?: 'in' | 'out';
  readonly words: MapRowWords;
  /** Toggle the picker; `keyboard` asks the picker to take the focus. */
  readonly onToggle?: ((keyboard: boolean) => void) | undefined;
  /** The inline picker, while open. */
  readonly children?: ReactNode;
}) {
  const state = guess !== null ? 'warn' : selected ? 'selected' : null;
  const keys = (event: KeyboardEvent<HTMLDivElement>) => {
    if (onToggle === undefined) { return; }
    if (event.key === 'Enter' || event.key === ' ' || (event.key === 'ArrowDown' && !open)) {
      event.preventDefault();
      onToggle(true);
    }
  };
  const interactive = onToggle !== undefined;
  const inner = <>
    <span className="map-label">{label}{tech === null || tech === undefined || tech === '' ? null : <span className="mono">{tech}</span>}</span>
    <span className="map-arrow" aria-hidden="true">{arrow === 'in' ? '←' : '→'}</span>
    <span className={fill === null ? 'map-fill map-none' : 'map-fill'}>
      {fill ?? nothing}
      {needed ? <span className="map-tag">{words.needed}</span> : null}
      {yours ? <span className="map-tag">{words.yours}</span> : null}
    </span>
    <span className="map-example">{example === null || example === undefined || fill === null ? null : <>{words.eg} <span className="mono">{example}</span></>}</span>
    {guess === null ? null : <span className="map-why"><b>{words.guess}</b> {guess}</span>}
    {note === null ? null : <span className="map-why">{note}</span>}
  </>;
  const picker = `map-pick-${id}`;
  return (
    <div className={open ? 'map-row-wrap map-row-open' : 'map-row-wrap'}>
      {interactive ? (
        <div
          className="map-row"
          data-field={id}
          role="button"
          tabIndex={0}
          aria-haspopup="listbox"
          aria-expanded={open}
          aria-controls={open ? picker : undefined}
          {...tone(state)}
          onClick={(event) => { onToggle(event.detail === 0); }}
          onKeyDown={keys}
        >
          {inner}
        </div>
      ) : <div className="map-row map-row-fixed" data-field={id} {...tone(state)}>{inner}</div>}
      {open && interactive ? <div id={picker}>{children}</div> : null}
    </div>
  );
}
