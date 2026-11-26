import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { en } from '../strings/en';
import { DismissButton } from './DismissButton';

const t = en.notifications;
const PANEL_MAX_FRACTION = 0.5;

export function RightPanel({ active, leaving, screen, ask, notices, onClose }: {
  readonly active: 'ask' | 'notifications' | null;
  readonly leaving: boolean;
  readonly screen: string;
  readonly ask: ReactNode;
  readonly notices: ReactNode;
  readonly onClose: () => void;
}) {
  const panel = useRef<HTMLElement>(null);
  const drag = useRef<{ x: number; width: number } | null>(null);
  const [width, setWidth] = useState(() => {
    try { return Number(localStorage.getItem('kyubi.panel.width')) || null; }
    catch { return null; }
  });
  const resize = (next: number) => {
    const element = panel.current;
    if (element === null) { return; }
    const styles = getComputedStyle(element);
    const min = Number.parseFloat(styles.getPropertyValue('--panel-min'));
    const max = element.parentElement === null ? next : element.parentElement.clientWidth * PANEL_MAX_FRACTION;
    setWidth(Math.round(Math.min(Math.max(next, min), max)));
  };
  useEffect(() => {
    if (width === null || active === null) { return; }
    const shell = panel.current?.parentElement;
    shell?.style.setProperty('--panel-preferred', `${String(width)}px`);
    try { localStorage.setItem('kyubi.panel.width', String(width)); } catch { /* resizing still works */ }
  }, [active, width]);
  const [last, setLast] = useState<'ask' | 'notifications'>('ask');
  const [asked, setAsked] = useState(false);
  // Detach the composer with the frame so a closed panel leaves no DOM and keeps its draft.
  const [askHost] = useState(() => document.createElement('div'));
  const mountAsk = useCallback((slot: HTMLDivElement | null) => {
    if (slot === null) { return; }
    slot.append(askHost);
    return () => { askHost.remove(); };
  }, [askHost]);
  if (active !== null && last !== active) { setLast(active); }
  if (active === 'ask' && !asked) { setAsked(true); }
  const showing = active ?? last;
  useEffect(() => {
    if (active === null) { return; }
    const element = panel.current;
    if (element === null) { return; }
    const close = element.querySelector<HTMLButtonElement>('.ask-header button');
    close?.focus({ preventScroll: true });
    if (active !== 'ask') { return; }
    const focusInput = () => {
      const input = [...element.querySelectorAll<HTMLElement>('[data-ask] textarea')]
        .find((candidate) => candidate.closest('[hidden]') === null);
      if (input === undefined || document.activeElement !== close) { return false; }
      input.focus({ preventScroll: true });
      return true;
    };
    if (focusInput()) { return; }
    const observer = new MutationObserver(() => { if (focusInput()) { observer.disconnect(); } });
    observer.observe(element, { childList: true, subtree: true });
    return () => { observer.disconnect(); };
  }, [active]);
  const frame = active === null && !leaving ? null : <aside ref={panel} className={leaving ? 'ask-panel ask-panel-leaving' : 'ask-panel'}
    aria-label={showing === 'ask' ? en.ask : t.title} inert={active === null}>
    <button className="right-panel-grip" type="button" aria-label={t.resize}
      onPointerDown={(event) => {
        drag.current = { x: event.clientX, width: panel.current?.clientWidth ?? 0 };
        event.currentTarget.setPointerCapture(event.pointerId);
      }}
      onPointerMove={(event) => {
        const start = drag.current;
        if (start !== null) { resize(start.width + start.x - event.clientX); }
      }}
      onLostPointerCapture={() => { drag.current = null; }}
      onKeyDown={(event) => {
        if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') { return; }
        event.preventDefault();
        const step = Number.parseFloat(getComputedStyle(event.currentTarget).getPropertyValue('--space-3'));
        resize((panel.current?.clientWidth ?? 0) + (event.key === 'ArrowLeft' ? step : -step));
      }} />
    <header className="ask-header"><div><h2 className="h3">{showing === 'ask' ? en.ask : t.title}</h2>
      {showing === 'ask' ? <p className="caption">{en.r2.beside(screen)}</p> : null}</div>
      <DismissButton label={showing === 'ask' ? en.r3.closeAsk : t.close} onClick={onClose} />
    </header>
    {asked ? <div className="right-panel-content" data-ask hidden={showing !== 'ask'} ref={mountAsk} /> : null}
    {showing === 'notifications' ? notices : null}
  </aside>;
  return <>{asked ? createPortal(ask, askHost) : null}{frame}</>;
}
