import { useEffect, useId, useRef, type KeyboardEvent, type ReactNode } from 'react';

export interface ConfirmDialogProps {
  readonly title: string;
  readonly body: string;
  readonly confirmLabel: string;
  readonly cancelLabel: string;
  readonly busy: boolean;
  readonly disabled?: boolean;
  readonly onConfirm: () => void;
  readonly onCancel: () => void;
  readonly children?: ReactNode;
}

const controls = 'button:not([disabled]), input:not([disabled]), select:not([disabled]), a[href]';

/**
 * Asks once before a change is made; the change happens only on the confirm button. While it
 * is open the keyboard stays inside it (Tab wraps, Escape cancels) and, when it closes, focus
 * goes back to where it was if that is still on the page.
 */
export function ConfirmDialog(props: ConfirmDialogProps) {
  const box = useRef<HTMLDivElement>(null);
  const first = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const bodyId = useId();
  const { onCancel, busy } = props;
  useEffect(() => {
    const before = document.activeElement;
    first.current?.focus();
    return () => {
      if (before instanceof HTMLElement && before.isConnected) {
        before.focus();
      }
    };
  }, []);
  const keys = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === 'Escape' && !busy) {
      event.preventDefault();
      onCancel();
      return;
    }
    if (event.key !== 'Tab' || box.current === null) {
      return;
    }
    const inside = [...box.current.querySelectorAll<HTMLElement>(controls)];
    const head = inside.at(0);
    const tail = inside.at(-1);
    if (head === undefined || tail === undefined) {
      event.preventDefault();
      return;
    }
    if (event.shiftKey && document.activeElement === head) {
      event.preventDefault();
      tail.focus();
    } else if (!event.shiftKey && document.activeElement === tail) {
      event.preventDefault();
      head.focus();
    }
  };
  return (
    <div className="scrim">
      {/* The dialog listens for Tab and Escape so the keyboard cannot leave it while it is open. */}
      {/* eslint-disable-next-line jsx-a11y/no-noninteractive-element-interactions */}
      <div ref={box} className="dialog" role="dialog" aria-modal="true" aria-labelledby={titleId} aria-describedby={bodyId} onKeyDown={keys}>
        <div className="panel-head">
          <h2 id={titleId} className="h3">
            {props.title}
          </h2>
        </div>
        <div className="panel-body">
          <p id={bodyId}>{props.body}</p>
          {props.children}
          <div className="acts">
            <button ref={first} type="button" className="btn" disabled={busy || props.disabled} onClick={props.onConfirm}>
              {props.confirmLabel}
            </button>
            <button type="button" className="btn-2" disabled={busy} onClick={props.onCancel}>
              {props.cancelLabel}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
