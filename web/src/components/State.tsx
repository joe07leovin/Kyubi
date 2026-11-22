// One way to show a state on a box, row or band (owner 2026-11-22: "errors don't need borders,
// rather background changes"): the part carries `data-tone`, set only here, and app.css tints its
// ground (--tint-error, --tint-warning, --tint-ok, --sel-bg). Never a state class or a coloured
// border; tools/states.test.ts refuses both.
import type { Tone } from './StatusBadge';

export type StateTone = Tone | 'selected';

/** The attribute that tints a part for `state`; nothing for `none` (a calm part keeps its ground). */
export function tone(state: StateTone | null | undefined): { readonly 'data-tone'?: StateTone } {
  return state === null || state === undefined || state === 'none' ? {} : { 'data-tone': state };
}
