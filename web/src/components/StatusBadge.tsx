export type Tone = 'ok' | 'warn' | 'fault' | 'pending' | 'none';

/** A state as word, shape and colour together, so it reads without colour. */
export function StatusBadge({ tone, label }: { readonly tone: Tone; readonly label: string }) {
  const state = tone === 'fault' ? 'state-fault' : tone === 'warn' ? 'state-warn' : tone === 'ok' ? 'state-ok' : '';
  return (
    <span className={`state ${state}`}>
      <span className={`mark mark-${tone}`} aria-hidden="true" />
      {label}
    </span>
  );
}
