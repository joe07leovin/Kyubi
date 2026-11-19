/** fault: loss or alarm; warn: stale or uncertain; ok: confirmed healthy; none: no word yet. */
export type Tone = 'ok' | 'warn' | 'fault' | 'none';

/** A state as word, shape and colour together, so it reads without colour. */
export function StatusBadge({ tone, label }: { readonly tone: Tone; readonly label: string }) {
  return (
    <span className={`state state-${tone}`}>
      <span className={`mark mark-${tone}`} aria-hidden="true" />
      {label}
    </span>
  );
}
