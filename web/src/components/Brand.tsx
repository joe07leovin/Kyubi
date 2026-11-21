import { en } from '../strings/en';

/**
 * The owner's logo, the whole fox (docs/designs/logo), drawn from the logo files themselves by
 * the stylesheet, the light or dark file following the theme; never recoloured. `named` adds the
 * name beside it; in the top bar the link around it carries the name. `hero` is the large fox,
 * the name under it, on the first screens (sign-in and first run; owner 2026-11-21).
 */
export function Brand({ named = false, hero = false }: { readonly named?: boolean; readonly hero?: boolean }) {
  return (
    <span className={hero ? 'brand-line brand-hero' : 'brand-line'}>
      <span className="brand-logo" aria-hidden="true" />
      {named ? <span className="brand-name">{en.shell.brand}</span> : null}
    </span>
  );
}
