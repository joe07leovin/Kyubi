import type { ReactNode } from 'react';
import { en } from '../strings/en';
import { DismissButton } from './DismissButton';
/** Where Ask's provider is chosen. */
export const ASK_SETUP_HREF = '#/settings?section=ask';

/**
 * The Ask panel; a screen that can be asked brings its own part (`children`). When no one can
 * answer (no provider, or Claude without a key) the panel says why, in the engine's words, and
 * links to Settings › Ask; the screen's part is shown only when Ask can answer.
 */
/** `upload` is the one upload flow's button, given by the app (a shared part imports no feature). */
export function AskPanel({ screen, onClose, setup, children, upload, leaving = false }: {
  readonly screen: string;
  readonly onClose: () => void;
  /** Whether Ask can answer and why not; null until it is read. */
  readonly setup: { readonly ready: boolean; readonly reason: string | null } | null;
  readonly children?: ReactNode;
  readonly upload?: ReactNode;
  /** Sliding out: kept on screen for the motion, not reachable. */
  readonly leaving?: boolean;
}) {
  const ready = setup?.ready === true;
  const reason = setup?.reason ?? en.r2.askMissing;
  return <aside className={leaving ? 'ask-panel ask-panel-leaving' : 'ask-panel'} aria-label={en.ask} inert={leaving}>
    <header className="ask-header"><div><h2 className="h3">{en.ask}</h2><p className="caption">{en.r2.beside(screen)}</p></div><DismissButton label={en.r3.closeAsk} onClick={onClose} /></header>
    {/* Only what Ask can do here (owner 2026-11-22: hide what isn't there): no disabled questions or input. */}
    {children !== undefined && ready ? children : <div className="ask-body">{ready
      ? <p>{en.r2.askNotHere}</p>
      : <p role="status"><span className="field-problem">{en.r2.askWhy(reason)}</span> <a href={ASK_SETUP_HREF}>{en.r2.askSetUp}</a></p>}{upload}</div>}
  </aside>;
}
