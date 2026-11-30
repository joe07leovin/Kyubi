import { StatusBadge } from './StatusBadge';
import type { ReactNode, Ref } from 'react';
import { Brand } from './Brand';
import { Icon } from './Icon';
import { tone } from './State';
import { Truncate } from './Truncate';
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
export function TopBar({ tabsRef, connection, crumb, box, askOpen, onAsk, noticesOpen, onNotices, faultCount, warningCount, toast }: { readonly tabsRef?: Ref<HTMLDivElement>; readonly connection?: 'offline' | 'stale' | 'live' | null; readonly crumb: readonly Crumb[]; readonly box: string | null; readonly askOpen: boolean; readonly onAsk: () => void; readonly noticesOpen: boolean; readonly onNotices: () => void; readonly faultCount: number; readonly warningCount: number; readonly toast?: ReactNode }) {
  const hasFault = faultCount > 0;
  const hasWarning = warningCount > 0;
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
      <div className="page-tabs" ref={tabsRef} />
      <div className="top-right">
        {/* Quiet when normal (review 2026-11-29): live says nothing on screen; colour only on a change. */}
        {connection === undefined || connection === null ? null : connection === 'live' ? <span className="sr-only">{en.shell.connection.live}</span> : <StatusBadge tone={connection === 'offline' ? 'fault' : 'warn'} label={en.shell.connection[connection]} />}
        {box === null ? null : <span className="box-name"><Truncate text={box} mono /></span>}
        {/* The bell alone (owner 2026-11-30, over the skill's "icons need a text label" line for this
            control): its name for screen readers, the same word as a tip on hover and focus. */}
        <button type="button" id="notifications-toggle" className="linkish notification-bell" aria-label={en.notifications.title} aria-expanded={noticesOpen} aria-describedby={hasFault || hasWarning ? "notifications-summary" : undefined} onClick={onNotices}>
          <Icon name="bell" />
          <span className="icon-tip" aria-hidden="true">{en.notifications.title}</span>
          {hasFault || hasWarning ? <span className="notification-dot" {...tone(hasFault ? 'fault' : 'warn')} /> : null}
        </button>
        {hasFault || hasWarning ? <span id="notifications-summary" className="sr-only">{en.notifications.summary(faultCount, warningCount)}</span> : null}
        {toast}
        <button type="button" id="ask-toggle" className="linkish" aria-expanded={askOpen} onClick={onAsk}>{en.ask}</button>
      </div>
    </header>
  );
}
