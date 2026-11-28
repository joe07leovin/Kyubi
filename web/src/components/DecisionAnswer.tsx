import { useState } from 'react';
import { en } from '../strings/en';
import { Button } from './Button';
import { Select } from './Select';

const t = en.decisionAnswer;
type Reason = keyof typeof t.reasons;
export type ProposalAnswer =
  | { answer: 'yes' }
  | { answer: 'not_sure'; to: string | null }
  | { answer: 'no'; reason: Reason; note: string | null }
  | { answer: 'instead'; value: string; reason: Reason; note: string | null };

export function DecisionAnswer({ choices, reasons, onAnswer, busy = false }: {
  readonly choices: readonly ProposalAnswer['answer'][];
  readonly reasons: readonly Reason[];
  readonly onAnswer: (answer: ProposalAnswer) => void;
  readonly busy?: boolean;
}) {
  const [choice, setChoice] = useState<ProposalAnswer['answer'] | null>(null);
  const [reason, setReason] = useState<Reason | null>(null);
  const [value, setValue] = useState('');
  const [note, setNote] = useState('');
  const [to, setTo] = useState('');
  const active = choice && choices.includes(choice) ? choice : null;
  const needsReason = active === 'no' || active === 'instead';
  const validReason = reason && reasons.includes(reason) ? reason : null;
  function submit() {
    if (busy || !active) { return; }
    if (active === 'not_sure') { onAnswer({ answer: active, to: to.trim() || null }); }
    if (active === 'no' && validReason) { onAnswer({ answer: active, reason: validReason, note: note.trim() || null }); }
    if (active === 'instead' && validReason && value.trim()) {
      onAnswer({ answer: active, value: value.trim(), reason: validReason, note: note.trim() || null });
    }
  }
  return <div className="decision-answer" role="group" aria-label={t.label}>
    <div className="actions">{choices.map((item) => <Button key={item} className="btn-2" disabled={busy}
      aria-pressed={item === 'yes' ? undefined : item === active}
      onClick={() => { if (item === 'yes') { onAnswer({ answer: item }); } else { setChoice(item); } }}>{t.choices[item]}</Button>)}</div>
    {active && <form className="form" onSubmit={(event) => { event.preventDefault(); submit(); }}>
      {active === 'instead' && <label>{t.value}<input className="input" required value={value} onChange={(e) => { setValue(e.target.value); }} /></label>}
      {needsReason && <><label>{t.reason}<Select required value={validReason ?? ''} onChange={(e) => { setReason(reasons.find((id) => id === e.target.value) ?? null); }}>
        <option value="">{t.choose}</option>{reasons.map((id) => <option value={id} key={id}>{t.reasons[id]}</option>)}
      </Select></label><label>{t.note}<input className="input" value={note} onChange={(e) => { setNote(e.target.value); }} /></label></>}
      {active === 'not_sure' && <label>{t.to}<input className="input" value={to} onChange={(e) => { setTo(e.target.value); }} /></label>}
      <Button type="submit" className="btn" busy={busy} disabled={(needsReason && !validReason) || (active === 'instead' && !value.trim())}>{t.send}</Button>
    </form>}
  </div>;
}
