// Selectable (docs/designs/kyubi-ui-components.md, owner 2026-11-23): one item of a list or grid
// a person picks. Its states by ground only, never a coloured border: rest bg-1 on the plate,
// hover bg-3, selected --sel-bg with --sel-fg and a medium title, focus the blued outline,
// failing the error tint, stale the warning tint (selected wins over both).
import type { ReactNode } from 'react';

export type SelectableState = 'ok' | 'failing' | 'stale';

export function Selectable({ selected, state = 'ok', label, onSelect, className, children, ...data }: {
  readonly selected: boolean;
  readonly state?: SelectableState;
  readonly label?: string;
  readonly onSelect: () => void;
  readonly className?: string;
  readonly children: ReactNode;
  readonly [data: `data-${string}`]: string | undefined;
}) {
  return (
    <button type="button" className={['selectable', className ?? ''].filter((c) => c !== '').join(' ')} data-state-tint={state === 'ok' ? undefined : state} aria-pressed={selected} aria-label={label} onClick={onSelect} {...data}>
      {children}
    </button>
  );
}
