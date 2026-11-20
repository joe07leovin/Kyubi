// What a person decides about names, as v27 draws it (decisions.html): grouped by machine, the
// reason once per group, one row per tag with what Kyubi proposes and how sure it is, and one
// action per row (Change, or Answer when Kyubi has no proposal). Confirming happens once, for
// all the rows that have a proposal, from the screen's foot. Holds no engine state.
import { Fragment, useState } from 'react';
import type { UnsureTag, UnsureView } from '../api/types';
import { en } from '../strings/en';
import { Correction } from './NamingTable';

const d = en.decisions;
const keyOf = (tag: UnsureTag) => `${tag.tag.device}\u0000${tag.tag.address}`;

/** A row Kyubi has a proposal for, with nothing in its way: one Confirm takes it. */
export const confirmable = (tag: UnsureTag) => tag.problems.length === 0 && tag.proposed !== '' && (tag.state === 'proposed' || tag.state === 'to_reconfirm');

/** The reason most of a group's tags share: said once, at the group's head. */
function why(tags: readonly UnsureTag[]): string {
  const counts = new Map<string, number>();
  for (const tag of tags) { counts.set(tag.reason, (counts.get(tag.reason) ?? 0) + 1); }
  return [...counts.entries()].sort((a, b) => b[1] - a[1])[0]?.[0] ?? '';
}

export function DecisionTable({ view, onCorrect }: {
  readonly view: UnsureView;
  /** A person typed the right name for one tag. */
  readonly onCorrect: (tag: UnsureTag, cells: Record<string, string>) => void;
}) {
  const [open, setOpen] = useState<string | null>(null);
  const groups = new Map<string, UnsureTag[]>();
  for (const tag of view.page.items) {
    const machine = tag.machine === '' ? d.noMachine : tag.machine;
    groups.set(machine, [...(groups.get(machine) ?? []), tag]);
  }
  return (
    <table className="decisions">
      <caption className="sr-only">{d.names}</caption>
      <thead><tr><th>{d.columns.what}</th><th>{d.columns.proposes}</th><th>{d.columns.sure}</th><th className="end"><span className="sr-only">{d.columns.action}</span></th></tr></thead>
      <tbody>
        {[...groups.entries()].map(([machine, tags]) => (
          <Fragment key={machine}>
            <tr className="decision-group"><th colSpan={4} scope="colgroup"><span className="kind">{d.names}</span><strong>{machine}</strong><span className="help">{why(tags)}</span></th></tr>
            {tags.map((tag) => {
              const key = keyOf(tag);
              const proposal = tag.proposed !== '';
              return (
                <Fragment key={key}>
                  <tr>
                    <td><span className="decision-what">{tag.name}</span>{tag.tag.address === tag.name ? null : <span className="mono help">{tag.tag.address}</span>}</td>
                    <td>{proposal ? tag.proposed : <span className="help">{d.notSure}</span>}</td>
                    <td className="help">{d.sureWord(tag.confidence)}</td>
                    <td className="end">
                      <button type="button" className="btn-2" aria-expanded={open === key} aria-label={proposal ? d.changeOf(tag.name) : d.answerOf(tag.name)} onClick={() => { setOpen(open === key ? null : key); }}>{proposal ? d.change : d.answer}</button>
                    </td>
                  </tr>
                  {open === key ? (
                    <tr className="detail-row"><td colSpan={4}>
                      <Correction tag={tag} view={view} enabled hint="" onCancel={() => { setOpen(null); }} onAsk={(cells) => { setOpen(null); onCorrect(tag, cells); }} />
                    </td></tr>
                  ) : null}
                </Fragment>
              );
            })}
          </Fragment>
        ))}
      </tbody>
    </table>
  );
}
