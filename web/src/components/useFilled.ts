// Which named fields of a form hold a value, read from the page itself. A browser's autofill
// sets a field's value without the events React listens to (and Chrome keeps an autofilled
// password hidden from scripts until the person touches the page, while it already shows as
// filled): so a field counts as filled when its value is not blank or the browser marks it as
// autofilled. Read again on every input or change, and on the animation the stylesheet starts
// on an autofilled field (`.input:-webkit-autofill`, app.css).
import { useState } from 'react';

const EVENTS = ['input', 'change', 'animationstart'] as const;

function autofilled(input: HTMLInputElement): boolean {
  for (const pseudo of [':autofill', ':-webkit-autofill']) {
    try {
      if (input.matches(pseudo)) { return true; }
    } catch {
      // A browser that does not know this selector: not autofilled by it.
    }
  }
  return false;
}

/** The names of the filled fields, joined by a newline (a stable snapshot). */
function read(form: HTMLFormElement | null, names: readonly string[]): string {
  if (form === null) { return ''; }
  return names.filter((name) => {
    const field = form.elements.namedItem(name);
    return field instanceof HTMLInputElement && (field.value.trim() !== '' || autofilled(field));
  }).join('\n');
}

/** A form's filled fields, read from the page: give `ref` to the form. */
export interface Filled {
  readonly ref: (form: HTMLFormElement | null) => (() => void) | undefined;
  readonly filled: ReadonlySet<string>;
}

/**
 * The filled fields among `names`. Listened to from the moment the form is in the page (its ref,
 * during the commit), so a value set before any effect runs is never missed.
 */
export function useFilled(names: readonly string[]): Filled {
  const [form, setForm] = useState<HTMLFormElement | null>(null);
  const [, setSeen] = useState(0);
  const ref = (element: HTMLFormElement | null) => {
    setForm(element);
    if (element === null) { return undefined; }
    const changed = () => { setSeen((n) => n + 1); };
    for (const event of EVENTS) { element.addEventListener(event, changed, true); }
    return () => { for (const event of EVENTS) { element.removeEventListener(event, changed, true); } };
  };
  const snapshot = read(form, names);
  return { ref, filled: new Set(snapshot === '' ? [] : snapshot.split('\n')) };
}

/** A submitted form: what a submit handler reads. */
export interface Submitted {
  readonly preventDefault: () => void;
  readonly currentTarget: HTMLFormElement;
}

/** A form's text value by field name ('' when absent), read at submit. */
export function formText(form: HTMLFormElement, name: string): string {
  const value = new FormData(form).get(name);
  return typeof value === 'string' ? value : '';
}
