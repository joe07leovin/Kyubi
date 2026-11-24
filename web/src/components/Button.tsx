// One button for every action that starts work in the engine (Next, Add, Test, Save, Install).
// While its request or job runs it is busy: disabled, so a second click does nothing, with its
// label kept and a small dial whose one hand sweeps (a static dot under reduced motion).
import type { ButtonHTMLAttributes, ReactNode } from 'react';

export function Button({ busy = false, disabled = false, children, type = 'button', ...rest }: Omit<ButtonHTMLAttributes<HTMLButtonElement>, 'type'> & {
  /** The work it started is running. */
  readonly busy?: boolean | undefined;
  readonly type?: 'button' | 'submit' | undefined;
  readonly children: ReactNode;
}) {
  return (
    <button {...rest} type={type} disabled={disabled || busy} aria-busy={busy ? true : undefined} data-busy={busy ? true : undefined}>
      {busy ? <span className="busy-dial" aria-hidden="true"><span /></span> : null}
      {children}
    </button>
  );
}
