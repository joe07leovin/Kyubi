// Stack (docs/designs/kyubi-ui-components.md): every list of cards or rows lays out through this
// one part, so two of them never touch: one column, the token gap between them (owner 2026-11-23).
import type { ReactNode } from 'react';

export type StackGap = 'tight' | 'rows' | 'cards';

/** `tight` 4px, `rows` 8px (default), `cards` 16px: the --space-1/2/3 tokens. */
export function Stack({ gap = 'rows', label, className, children }: {
  readonly gap?: StackGap;
  readonly label?: string;
  readonly className?: string;
  readonly children: ReactNode;
}) {
  return <div className={['stack', `stack-${gap}`, className ?? ''].filter((c) => c !== '').join(' ')} role={label === undefined ? undefined : 'group'} aria-label={label}>{children}</div>;
}
