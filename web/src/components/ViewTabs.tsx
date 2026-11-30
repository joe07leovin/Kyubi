import { en } from '../strings/en';

export interface Tab<T extends string> {
  readonly id: T;
  readonly label: string;
  /** A count beside the label (In 4). */
  readonly count?: number | undefined;
  /** Set for a part Kyubi does not have yet: shown once, marked with this word, not openable. */
  readonly soon?: string | undefined;
}

/** The section switch: native buttons, the selection announced without colour. */
export function ViewTabs<T extends string>({ label, tabs, selected, onSelect }: {
  readonly label: string;
  readonly tabs: readonly Tab<T>[];
  readonly selected: T;
  readonly onSelect: (id: T) => void;
}) {
  return <div className="view-tabs" role="group" aria-label={label}>
    {/* A tab for something Kyubi does not have is not drawn (owner 2026-11-22). */}
    {tabs.filter((tab) => tab.soon === undefined).map((tab) => <button key={tab.id} type="button" aria-pressed={selected === tab.id} onClick={() => { onSelect(tab.id); }}>{tab.label}{tab.count === undefined ? null : <span className="tab-count">{en.count(tab.count)}</span>}</button>)}
  </div>;
}
