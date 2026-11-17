import { useEffect, useRef, type ReactNode } from 'react';

export interface ConfirmDialogProps {
  readonly title: string;
  readonly body: string;
  readonly confirmLabel: string;
  readonly cancelLabel: string;
  readonly busy: boolean;
  readonly onConfirm: () => void;
  readonly onCancel: () => void;
  readonly children?: ReactNode;
}

/** Asks once before a change is made; the change happens only on the confirm button. */
export function ConfirmDialog(props: ConfirmDialogProps) {
  const first = useRef<HTMLButtonElement>(null);
  const { onCancel } = props;
  useEffect(() => {
    first.current?.focus();
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        onCancel();
      }
    };
    document.addEventListener('keydown', escape);
    return () => {
      document.removeEventListener('keydown', escape);
    };
  }, [onCancel]);
  return (
    <div
      className="dialog"
      role="dialog"
      aria-modal="true"
      aria-labelledby="confirm-title"
    >
      <div className="panel-head">
        <h2 id="confirm-title" className="h3">
          {props.title}
        </h2>
      </div>
      <div className="panel-body">
        <p>{props.body}</p>
        {props.children}
        <div className="acts">
          <button ref={first} type="button" className="btn" disabled={props.busy} onClick={props.onConfirm}>
            {props.confirmLabel}
          </button>
          <button type="button" className="btn-2" disabled={props.busy} onClick={props.onCancel}>
            {props.cancelLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
