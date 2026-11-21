/** One labelled text input: the label above, an error under it, never a floating label. */
export function TextField({ id, label, value, onChange, type = 'text', autoComplete = 'off', placeholder, error, required }: {
  readonly id: string;
  readonly label: string;
  readonly value: string;
  readonly onChange: (value: string) => void;
  readonly type?: 'text' | 'password' | undefined;
  readonly autoComplete?: string | undefined;
  readonly placeholder?: string | undefined;
  /** Why the value was not accepted, in plain words. */
  readonly error?: string | null | undefined;
  readonly required?: boolean | undefined;
}) {
  const problem = error ?? null;
  return (
    <div className="field">
      <label htmlFor={id}>{label}</label>
      <input
        id={id}
        className="input"
        type={type}
        autoComplete={autoComplete}
        placeholder={placeholder}
        value={value}
        required={required}
        aria-invalid={problem === null ? undefined : true}
        aria-describedby={problem === null ? undefined : `${id}-problem`}
        onChange={(e) => {
          onChange(e.target.value);
        }}
      />
      {problem === null ? null : <p id={`${id}-problem`} className="field-problem" role="alert">{problem}</p>}
    </div>
  );
}
