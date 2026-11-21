import type { ReactNode } from 'react';

/**
 * A form line that cannot be typed into here: the label above, as every field, and the value as
 * it stands (a fact Kyubi holds, or "not in this version" for a field Kyubi does not have yet).
 */
export function FixedField({ label, children, muted = false }: { readonly label: string; readonly children: ReactNode; readonly muted?: boolean }) {
  return (
    <div className="field">
      <span className="field-label">{label}</span>
      <span className={muted ? 'fixed-value help' : 'fixed-value'}>{children}</span>
    </div>
  );
}
