import type { ReactNode } from 'react';
import { Aperture } from './Aperture';
import { ViewTabs } from './ViewTabs';

export interface PayloadPiece { readonly text: string; readonly field: string | null }
export interface PayloadItem { readonly place: string; readonly pieces: readonly PayloadPiece[] }

/** Stable keys: each item and piece by where its text starts in what is shown. */
function keyed(items: readonly PayloadItem[]) {
  let offset = 0;
  return items.map((item) => {
    const key = `${item.place}@${String(offset)}`;
    const pieces = item.pieces.map((piece) => {
      const at = `${piece.field ?? ''}@${String(offset)}`;
      offset += piece.text.length + 1;
      return { key: at, piece };
    });
    offset += 1;
    return { key, item, pieces };
  });
}

/** What crosses the far side's edge, in an aperture beside a map: on an output "Will send", built
 * by the code that delivers with the pieces the highlighted line produced marked, and "What
 * arrived", read back from the target; on a source what is waiting and why. Every word and item
 * comes from the screen; nothing here renders a payload of its own. */
export function PayloadPreview<T extends string>({ label, tabs, view, onView, source, items, highlight, unavailable, foot }: {
  readonly label: string;
  /** The views it switches between (one is shown without a switch). */
  readonly tabs: { readonly label: string; readonly views: readonly { readonly id: T; readonly label: string }[] };
  readonly view: T;
  readonly onView: (view: T) => void;
  /** Where the shown payload comes from (the reading, its age). */
  readonly source: ReactNode;
  readonly items: readonly PayloadItem[];
  /** The field whose pieces are marked. */
  readonly highlight: string | null;
  /** Why nothing is shown, in plain words. */
  readonly unavailable: string | null;
  readonly foot: string | null;
}) {
  return (
    <Aperture element="aside" label={label} className="payload">
      <div className="payload-head">
        {tabs.views.length > 1 ? <ViewTabs label={tabs.label} selected={view} onSelect={onView} tabs={tabs.views} /> : <h3 className="payload-title">{tabs.views[0]?.label}</h3>}
        <span className="payload-source">{source}</span>
      </div>
      <div className="payload-body" aria-live="polite">
        {unavailable === null ? null : <p className="payload-said" role="status">{unavailable}</p>}
        {keyed(items).map(({ key, item, pieces }) => (
          <pre key={key} className="payload-item">
            <span className="payload-place">{item.place}</span>{'\n'}
            {pieces.map(({ key: at, piece }) => piece.field === null
              ? <span key={at}>{piece.text}</span>
              : <mark key={at} className={piece.field === highlight ? 'payload-piece payload-on' : 'payload-piece'} data-field={piece.field}>{piece.text}</mark>)}
          </pre>
        ))}
      </div>
      {foot === null ? null : <p className="payload-foot">{foot}</p>}
    </Aperture>
  );
}
