import { en } from '../strings/en';
/** A bounded cursor page without a fabricated total when the engine supplies none. */
export function CursorControls({ label, previous, next }: { readonly label: string; readonly previous: (() => void) | null; readonly next: (() => void) | null }) {
  return <div className="pager" role="group" aria-label={en.pager.label(label)}>
    <button type="button" className="btn-2" disabled={previous === null} onClick={() => { previous?.(); }}>{en.pager.previous}</button>
    <button type="button" className="btn-2" disabled={next === null} onClick={() => { next?.(); }}>{en.pager.next}</button>
  </div>;
}
