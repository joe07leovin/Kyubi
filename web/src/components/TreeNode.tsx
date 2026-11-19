import { useState, type ReactNode } from 'react';

export interface TreeItem {
  readonly id: string;
  readonly label: string;
  readonly detail: string | null;
  readonly children: number;
}

export interface TreeNodeProps {
  readonly item: TreeItem;
  readonly onSelect?: (id: string) => void;
  readonly selected?: string | undefined;
  readonly selectLabel?: (label: string) => string;
  /** Renders the children of an opened node; the same part is used again for each of them. */
  readonly open: (id: string) => ReactNode;
  readonly openLabel: (label: string) => string;
  readonly closeLabel: (label: string) => string;
}

/** One node of a tree: site, area, line, machine and signal all use this same part. */
export function TreeNode({ item, open, openLabel, closeLabel, onSelect, selected, selectLabel }: TreeNodeProps) {
  const [expanded, setExpanded] = useState(false);
  const label = (
    <span className="tree-label">
      <span>{item.label}</span>
      {item.detail === null ? null : <span className="tree-level">{item.detail}</span>}
    </span>
  );
  return (
    <li>
      <div className="tree-node">
        {item.children > 0 ? (
          <button
            type="button"
            className="tree-toggle"
            aria-expanded={expanded}
            aria-current={selected === item.id ? true : undefined}
            aria-label={expanded ? closeLabel(item.label) : openLabel(item.label)}
            onClick={() => {
              setExpanded(!expanded);
              onSelect?.(item.id);
            }}
          >
            {label}
          </button>
        ) : (
          onSelect === undefined ? label : <button type="button" className="tree-toggle" aria-current={selected === item.id ? true : undefined} aria-label={selectLabel?.(item.label)} onClick={() => { onSelect(item.id); }}>{label}</button>
        )}
      </div>
      {expanded ? <ul>{open(item.id)}</ul> : null}
    </li>
  );
}
