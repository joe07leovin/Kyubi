import { Brand } from './Brand';
import { en } from '../strings/en';

export interface Crumb {
  readonly label: string;
  /** Where the part leads; the last part (where you are) has none. */
  readonly href?: string | undefined;
}

/**
 * The frame's one top row, the watch case: Kyubi (home) above the rail, where you are, this
 * box's name and Ask. Who is viewing, the theme and Log out live in Settings.
 */
export function TopBar({ crumb, box, askOpen, onAsk }: { readonly crumb: readonly Crumb[]; readonly box: string | null; readonly askOpen: boolean; readonly onAsk: () => void }) {
  return (
    <header className="top-bar">
      <a className="brand" href="#/" aria-label={en.shell.home}><Brand /></a>
      <nav className="crumb" aria-label={en.shell.crumb}>
        <ol>
          {crumb.map((part) => (
            <li key={part.label}>{part.href === undefined ? <span aria-current="location">{part.label}</span> : <a href={part.href}>{part.label}</a>}</li>
          ))}
        </ol>
      </nav>
      <div className="top-right">
        {box === null ? null : <span className="mono" title={en.shell.box}>{box}</span>}
        <button type="button" className="linkish" aria-expanded={askOpen} onClick={onAsk}>{en.ask}</button>
      </div>
    </header>
  );
}
