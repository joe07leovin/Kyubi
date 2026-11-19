import { en } from '../strings/en';

export interface PagerProps {
  /** What is paged, for the label: "tags". */
  readonly what: string;
  /** Zero-based page number and how many items fit on a page (the engine's setting). */
  readonly index: number;
  readonly pageItems: number;
  readonly shown: number;
  readonly total: number;
  readonly onPrevious: (() => void) | null;
  readonly onNext: (() => void) | null;
}

/** Previous and next page of a long list; only one page is in the screen at a time. */
export function Pager({ what, index, pageItems, shown, total, onPrevious, onNext }: PagerProps) {
  const from = shown === 0 ? 0 : index * pageItems + 1;
  return (
    <nav className="pager" aria-label={en.pager.label(what)}>
      <p className="figure">{en.pager.range(from, index * pageItems + shown, total)}</p>
      {onPrevious === null && onNext === null ? null : (
        <span className="acts">
          <button type="button" className="btn-2" disabled={onPrevious === null} onClick={onPrevious ?? undefined}>
            {en.pager.previous}
          </button>
          <button type="button" className="btn-2" disabled={onNext === null} onClick={onNext ?? undefined}>
            {en.pager.next}
          </button>
        </span>
      )}
    </nav>
  );
}
