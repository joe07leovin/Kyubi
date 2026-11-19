import type { ReactNode } from 'react';

export interface Choice {
  readonly id: string;
  readonly title: string;
  /** Lines under the title: what it is, what it holds. */
  readonly detail: ReactNode;
  /** A short fact beside the title (In use here, Installed). */
  readonly flag?: string | null | undefined;
}

/**
 * Options compared side by side, one to pick: a native radio group drawn as bordered cards
 * (a border because they are compared and chosen). The arrow keys move between them.
 */
export function ChoiceCards({ label, name, choices, selected, onSelect }: {
  readonly label: string;
  readonly name: string;
  readonly choices: readonly Choice[];
  readonly selected: string | null;
  readonly onSelect: (id: string) => void;
}) {
  return (
    <fieldset className="choice-cards">
      <legend>{label}</legend>
      {choices.map((choice) => (
        <label key={choice.id} className="choice-card" data-selected={selected === choice.id}>
          <input type="radio" name={name} value={choice.id} checked={selected === choice.id} onChange={() => { onSelect(choice.id); }} />
          <span className="choice-top"><span className="choice-title">{choice.title}</span>{choice.flag === null || choice.flag === undefined ? null : <span className="caption">{choice.flag}</span>}</span>
          <span className="choice-detail">{choice.detail}</span>
        </label>
      ))}
    </fieldset>
  );
}
