// What a person decides about names, as v27 draws it (decisions.html): grouped by machine, one
// row per tag with what Kyubi proposes and how sure it is, and one action per row (Change, or
// Answer when Kyubi has no proposal). A group head appears only when it holds two or more tags,
// with their count and one action for all of them; a lone tag is one row with its reason under
// its name. Confirming every proposal at once happens from the screen's foot. Holds no engine
// state.
import { Fragment, useState } from 'react';
import type { UnsureTag, UnsureView } from '../api/types';
import { en } from '../strings/en';
import { Correction } from './NamingTable';

const d = en.decisions;
const keyOf = (tag: UnsureTag) => `${tag.tag.device}\u0000${tag.tag.address}`;

/** A row Kyubi has a proposal for, with nothing in its way: one Confirm takes it. */
export const confirmable = (tag: UnsureTag) => tag.problems.length === 0 && tag.proposed !== '' && (tag.state === 'proposed' || tag.state === 'to_reconfirm');

/** What a person can do about a tag, in plain words: the part of its name the pattern does not
 * place and the first level it could be, from the engine's data; else the engine's own reason. */
export function reasonOf(tag: UnsureTag): string {
  const level = tag.missing[0];
  return tag.unmatched !== '' && level !== undefined ? d.notInPattern(tag.unmatched, level) : tag.reason;
}

/** The reason most of a group's tags share: said once, at the group's head. */
function why(tags: readonly UnsureTag[]): string {
  const counts = new Map<string, number>();
  for (const tag of tags) { const r = reasonOf(tag); counts.set(r, (counts.get(r) ?? 0) + 1); }
  return [...counts.entries()].sort((a, b) => b[1] - a[1])[0]?.[0] ?? '';
}

export function DecisionTable({ view, onCorrect, onConfirm }: {
  readonly view: UnsureView;
  /** A person typed the right name for one tag. */
  readonly onCorrect: (tag: UnsureTag, cells: Record<string, string>) => void;
  /** A person confirmed every proposal of one group. */
  readonly onConfirm: (tags: readonly UnsureTag[]) => void;
}) {
  const [open, setOpen] = useState<string | null>(null);
  const groups = new Map<string, UnsureTag[]>();
  for (const tag of view.page.items) {
    const machine = tag.machine === '' ? d.noMachine : tag.machine;
    groups.set(machine, [...(groups.get(machine) ?? []), tag]);
  }
  const row = (tag: UnsureTag, lone: boolean) => {
    const key = keyOf(tag);
    const proposal = tag.proposed !== '';
    const reason = lone ? reasonOf(tag) : '';
    return (
      <Fragment key={key}>
        <tr>
          <td>
            <span className="decision-what">{tag.name}</span>
            {tag.tag.address === tag.name ? null : <span className="mono help">{tag.tag.address}</span>}
            {reason === '' ? null : <span className="decision-why help">{reason}</span>}
          </td>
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
  };
  return (
    <table className="decisions">
      <caption className="sr-only">{d.names}</caption>
      <thead><tr className="decisions-head"><th scope="col">{d.columns.what}</th><th scope="col">{d.columns.proposes}</th><th scope="col">{d.columns.sure}</th><th scope="col" className="end"><span className="sr-only">{d.columns.action}</span></th></tr></thead>
      {[...groups.entries()].map(([machine, tags]) => {
          if (tags.length === 1) {
            const [only] = tags;
            return only === undefined ? null : <tbody key={machine}>{row(only, true)}</tbody>;
          }
          const ready = tags.filter(confirmable);
          // A group reads as one block: a gap above it, then its head and its tags on one tint,
          // the tags inset under the head.
          return (
            <tbody key={machine} className="decision-block">
              <tr className="decision-gap" aria-hidden="true"><td colSpan={4} /></tr>
              <tr className="decision-group">
                <th colSpan={3} scope="colgroup"><span className="kind">{d.groupCount(tags.length)}</span><strong>{machine}</strong><span className="help">{why(tags)}</span></th>
                <td className="end">{ready.length === 0 ? null : <button type="button" className="btn-2" onClick={() => { onConfirm(ready); }}>{d.confirmGroup(ready.length, machine)}</button>}</td>
              </tr>
              {tags.map((tag) => row(tag, false))}
            </tbody>
          );
        })}
    </table>
  );
}
