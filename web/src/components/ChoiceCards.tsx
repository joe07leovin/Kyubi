import type { ReactNode } from 'react';

export interface Choice {
  readonly id: string;
  readonly title: string;
  /** Lines under the title: what it is, what it holds; none for a tile. */
  readonly detail: ReactNode;
  /** A short fact beside the title (In use here, Installed). */
  readonly flag?: string | null | undefined;
}

/**
 * Options compared side by side, one to pick: a native radio group drawn as tiles (a border
 * because they are compared and chosen). The arrow keys move between them. A last tile can name
 * an option that is not in this version, shown but not choosable.
 */
export function ChoiceCards({ label, name, choices, selected, onSelect, later, laterNote }: {
  readonly label: string;
  readonly name: string;
  readonly choices: readonly Choice[];
  readonly selected: string | null;
  readonly onSelect: (id: string) => void;
  readonly later?: string | undefined;
  readonly laterNote?: string | undefined;
}) {
  return (
    <fieldset className="choice-cards">
      <legend className="caption">{label}</legend>
      {choices.map((choice) => (
        <label key={choice.id} className="choice-card" data-selected={selected === choice.id}>
          <input type="radio" name={name} value={choice.id} checked={selected === choice.id} onChange={() => { onSelect(choice.id); }} />
          <span className="choice-top"><span className="choice-title">{choice.title}</span>{choice.flag === null || choice.flag === undefined ? null : <small>{choice.flag}</small>}</span>
          {choice.detail === null ? null : <span className="choice-detail">{choice.detail}</span>}
        </label>
      ))}
      {later === undefined ? null : <span className="choice-card choice-later"><span className="choice-top"><span className="choice-title">{later}</span>{laterNote === undefined ? null : <small>{laterNote}</small>}</span></span>}
    </fieldset>
  );
}
