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
    {tabs.map((tab) => tab.soon === undefined
      ? <button key={tab.id} type="button" aria-pressed={selected === tab.id} onClick={() => { onSelect(tab.id); }}>{tab.label}{tab.count === undefined ? null : <span className="tab-count">{tab.count}</span>}</button>
      : <button key={tab.id} type="button" aria-disabled="true" className="tab-soon">{tab.label}<span className="tab-count">{tab.soon}</span></button>)}
  </div>;
}
