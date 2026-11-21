import { en } from '../strings/en';

/**
 * Kyubi's mark and name, for pages outside the frame (the first-run wizard): the same "K" the
 * frame's top bar carries in v27, drawn in the text colour so it follows the light and dark
 * themes.
 */
export function Brand() {
  return (
    <p className="brand-line">
      <span className="brand-mark" aria-hidden="true">{en.shell.mark}</span>
      <span className="brand-name">{en.shell.brand}</span>
    </p>
  );
}
