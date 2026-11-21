/**
 * An adapter's picture: the single-colour line icon its package brings as data (path strings on
 * a 16 grid, drawn as plain paths, never as markup), or one neutral package outline when it
 * brings none. No vendor icon lives in the web code.
 */
export function AdapterIcon({ paths }: { readonly paths?: readonly string[] | null | undefined }) {
  const drawn = paths === null || paths === undefined || paths.length === 0 ? NEUTRAL : paths;
  return (
    <svg className="adapter-icon" viewBox="0 0 16 16" aria-hidden="true">
      {drawn.map((d) => <path key={d} d={d} />)}
    </svg>
  );
}

/** A box with a lid: "a package", saying nothing about what it speaks. */
const NEUTRAL: readonly string[] = ['M2.5 5.5 8 3l5.5 2.5v5L8 13l-5.5-2.5z', 'M2.5 5.5 8 8l5.5-2.5M8 8v5'];
