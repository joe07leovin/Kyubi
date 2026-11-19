/** V26's section switch: native buttons, with selection announced without colour. */
export function ViewTabs<T extends string>({ label, tabs, selected, onSelect }: {
  readonly label: string;
  readonly tabs: readonly { readonly id: T; readonly label: string }[];
  readonly selected: T;
  readonly onSelect: (id: T) => void;
}) {
  return <div className="view-tabs" role="group" aria-label={label}>
    {tabs.map((tab) => <button key={tab.id} type="button" aria-pressed={selected === tab.id} onClick={() => { onSelect(tab.id); }}>{tab.label}</button>)}
  </div>;
}
