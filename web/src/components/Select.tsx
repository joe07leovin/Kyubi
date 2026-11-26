// Every select on the screens (owner 2026-11-25): the native control without its own arrow, the
// field's height and padding, one chevron (Icon) inset by the field padding, room kept so the
// chosen text ends in an ellipsis before it. States by tint: an invalid choice tints the ground
// through State.tsx. tools/selects.test.ts refuses a <select> anywhere else.
import type { ComponentProps } from 'react';
import { Icon } from './Icon';
import { tone } from './State';

export function Select({ invalid = false, className, ...rest }: Omit<ComponentProps<'select'>, 'aria-invalid'> & {
  /** The choice was refused: the ground is tinted (the reason is said under the field). */
  readonly invalid?: boolean | undefined;
}) {
  return (
    <span className="select-box" {...tone(invalid ? 'fault' : null)}>
      <select {...rest} className={className === undefined ? 'select' : `select ${className}`} aria-invalid={invalid ? true : undefined} />
      <Icon name="chevron-down" />
    </span>
  );
}
