import type { ReactNode } from 'react';

/** What a technical field turns off (also for textareas typed with technical words). */
export const TECHNICAL = { spellCheck: false, autoCapitalize: 'off', autoCorrect: 'off' } as const;

/** One labelled text input: the label above, an error under it, never a floating label. */
export function TextField({ id, label, value, onChange, name, type = 'text', autoComplete = 'off', placeholder, error, required, disabled, inputMode, technical = false }: {
  readonly id: string;
  readonly label: ReactNode;
  /** Without a value the field is the page's own (read through its form, as autofill sets it). */
  readonly value?: string | undefined;
  readonly onChange?: ((value: string) => void) | undefined;
  /** The field's name in its form (FormData). */
  readonly name?: string | undefined;
  readonly type?: 'text' | 'password' | 'search' | undefined;
  readonly autoComplete?: string | undefined;
  readonly placeholder?: string | undefined;
  /** Why the value was not accepted, in plain words. */
  readonly error?: string | null | undefined;
  readonly required?: boolean | undefined;
  readonly disabled?: boolean | undefined;
  /** The keyboard a phone offers (a code: numbers). */
  readonly inputMode?: 'text' | 'numeric' | undefined;
  /** A host, topic, id, path, code or tag name: no spelling check, no capitals or corrections. */
  readonly technical?: boolean | undefined;
}) {
  const problem = error ?? null;
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        className="input"
        type={type}
        inputMode={inputMode}
        autoComplete={autoComplete}
        placeholder={placeholder}
        name={name}
        value={value}
        required={required}
        disabled={disabled}
        {...(technical ? TECHNICAL : {})}
        aria-invalid={problem === null ? undefined : true}
        aria-describedby={problem === null ? undefined : `${id}-problem`}
        onChange={(e) => {
          onChange?.(e.target.value);
        }}
      />
      {problem === null ? null : <p id={`${id}-problem`} className="field-problem" role="alert">{problem}</p>}
    </div>
  );
}
