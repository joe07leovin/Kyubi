import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { Aperture } from './Aperture';

export interface PickerOption {
  /** '' is "nothing". */
  readonly id: string;
  readonly label: string;
  readonly example?: string | null | undefined;
  /** Drawn after a rule (the "nothing" choice). */
  readonly apart?: boolean;
}

/** The choices for one map row, inline under it in an aperture, never an overlay (owner
 * 2026-11-25). A listbox: Up, Down, Home and End move, Enter or Space picks, Esc, Tab or a click
 * outside closes and the focus goes back to the row. Moving onto a choice, by mouse or key, is
 * reported (`onTry`), so the payload beside the map shows what it would send. */
export function InlinePicker({ label, heading, options, current, onPick, onTry, onClose }: {
  readonly label: string;
  readonly heading: string;
  readonly options: readonly PickerOption[];
  readonly current: string;
  readonly onPick: (id: string) => void;
  /** The choice moved onto; undefined when none is (back to the row's own). */
  readonly onTry: (id: string | undefined) => void;
  /** `focusRow`: give the focus back to the row (Esc, a click on nothing). */
  readonly onClose: (focusRow: boolean) => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  const start = Math.max(0, options.findIndex((o) => o.id === current));
  const [active, setActive] = useState(start);
  const tried = useRef(onTry);
  const closed = useRef(onClose);
  useEffect(() => { tried.current = onTry; closed.current = onClose; });
  // Opened from the keyboard or the mouse alike, the current choice takes the focus.
  useEffect(() => {
    box.current?.querySelectorAll<HTMLElement>('[role="option"]')[start]?.focus();
  }, [start]);
  useEffect(() => {
    const away = (event: MouseEvent) => {
      const target = event.target instanceof Element ? event.target : null;
      const wrap = box.current?.closest('.map-row-wrap');
      if (target === null || wrap?.contains(target) === true) { return; }
      // Another row's click opens that row; a click on nothing gives the focus back to this row.
      closed.current(target.closest('button, a, input, [role="button"]') === null);
    };
    document.addEventListener('mousedown', away);
    return () => { document.removeEventListener('mousedown', away); };
  }, []);
  const move = (index: number) => {
    const next = Math.max(0, Math.min(options.length - 1, index));
    setActive(next);
    box.current?.querySelectorAll<HTMLElement>('[role="option"]')[next]?.focus();
    tried.current(options[next]?.id);
  };
  const keys = (event: KeyboardEvent<HTMLDivElement>) => {
    const go = { ArrowDown: active + 1, ArrowUp: active - 1, Home: 0, End: options.length - 1 }[event.key];
    if (go !== undefined) { event.preventDefault(); move(go); return; }
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      const chosen = options[active];
      if (chosen !== undefined) { onPick(chosen.id); }
      return;
    }
    if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); onClose(true); return; }
    if (event.key === 'Tab') { onClose(false); }
  };
  return (
    <Aperture className="picker">
      <p className="picker-head" aria-hidden="true">{heading}</p>
      <div ref={box} role="listbox" aria-label={label} tabIndex={-1} onMouseLeave={() => { onTry(undefined); }}>
        {options.map((o, index) => (
          <div
            key={o.id}
            role="option"
            className={o.apart === true ? 'picker-option picker-apart' : 'picker-option'}
            data-part={o.id}
            aria-selected={o.id === current}
            tabIndex={index === active ? 0 : -1}
            onKeyDown={keys}
            onMouseEnter={() => { setActive(index); onTry(o.id); }}
            onClick={() => { onPick(o.id); }}
          >
            <span>{o.label}</span>
            <span className="mono">{o.example ?? ''}</span>
          </div>
        ))}
      </div>
    </Aperture>
  );
}
