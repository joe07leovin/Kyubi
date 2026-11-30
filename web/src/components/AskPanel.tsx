import type { ReactNode } from 'react';
import { en } from '../strings/en';
/** Where Ask's provider is chosen. */
export const ASK_SETUP_HREF = '#/settings?section=ask';

/**
 * The Ask panel; a screen that can be asked brings its own part (`children`). When no one can
 * answer (no provider, or Claude without a key) the panel says why, in the engine's words, and
 * links to Settings › Ask; the screen's part is shown only when Ask can answer.
 */
/** `upload` is the one upload flow's button, given by the app (a shared part imports no feature). */
export function AskPanel({ setup, children, upload }: {
  readonly setup: { readonly ready: boolean; readonly reason: string | null; readonly provider?: string } | null;
  readonly children?: ReactNode;
  readonly upload?: ReactNode;
}) {
  const ready = setup?.ready === true;
  const reason = setup?.reason ?? en.r2.askMissing;
  return <>
    {children !== undefined && ready ? children : <div className="ask-body">{ready
      ? <p>{en.r2.askNotHere}</p>
      // Switched off on purpose is a choice, said plainly; red only when Ask was meant to work and cannot (review 2026-11-29).
      : <p role="status"><span className={setup?.provider === 'off' ? 'help' : 'field-problem'}>{en.r2.askWhy(reason)}</span> <a href={ASK_SETUP_HREF}>{en.r2.askSetUp}</a></p>}{upload}</div>}
  </>;
}
