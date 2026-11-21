import { en } from '../strings/en';

/**
 * The owner's logo, the whole fox (docs/designs/logo), drawn from the logo files themselves by
 * the stylesheet, the light or dark file following the theme; never recoloured. `named` adds the
 * name beside it (the first-run wizard); in the top bar the link around it carries the name.
 */
export function Brand({ named = false }: { readonly named?: boolean }) {
  return (
    <span className="brand-line">
      <span className="brand-logo" aria-hidden="true" />
      {named ? <span className="brand-name">{en.shell.brand}</span> : null}
    </span>
  );
}
