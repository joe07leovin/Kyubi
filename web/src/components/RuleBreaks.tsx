// RuleBreaks (docs/designs/kyubi-ui-components.md): the rules of the ontology a machine or a
// change breaks, one line each, in plain words with the rule's own sentence and its pack; a
// draft rule is a warning. An action per line when the caller gives one.
import type { ReactNode } from 'react';
import type { ViolationView } from '../api/types';
import { en } from '../strings/en';

const b = en.breaks;

export function breachWords(v: ViolationView): string {
  return b.line(v.breach, v.node.label, v.what, v.other?.label ?? null);
}

export function RuleBreaks({ items, action }: {
  readonly items: readonly ViolationView[];
  readonly action?: ((v: ViolationView) => ReactNode) | undefined;
}) {
  return (
    <ul className="plain facts-list rule-breaks">
      {items.map((v) => (
        <li key={`${v.node.id}\u0000${v.rule}\u0000${v.other?.id ?? ''}`} className={`version-row${v.draft ? ' rule-warn' : ''}`}>
          <span>
            <span className="rule-break">{breachWords(v)}</span>
            <small className="help"> {b.rule(v.rule, v.source)}{v.draft ? ` · ${b.draft}` : ''}</small>
          </span>
          {action === undefined ? null : action(v)}
        </li>
      ))}
    </ul>
  );
}
