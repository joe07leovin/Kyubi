import { useState } from 'react';
import type { LanguageDecision, LanguageReviewRow } from '../../api/types';
import { Button } from '../../components/Button';
import { Select } from '../../components/Select';
import { en } from '../../strings/en';

const t = en.languages;

export function WordingActions({ language, row, busy, submit }: {
  readonly language: string;
  readonly row: LanguageReviewRow;
  readonly busy: boolean;
  readonly submit: (decision: LanguageDecision) => Promise<boolean>;
}) {
  const [choice, setChoice] = useState(row.candidates.length === 1 ? row.candidate_digests[0] ?? '' : '');
  const [editing, setEditing] = useState(false);
  const [label, setLabel] = useState('');
  const [synonyms, setSynonyms] = useState('');
  const [back, setBack] = useState('');
  const selected = row.candidates[row.candidate_digests.indexOf(choice)];
  const link = row.group === 'link_kind';
  if (editing) {
    return <form className="language-word-editor" onSubmit={(event) => {
      event.preventDefault();
      void submit({ operation: 'language_set_wording', language, id: row.id, label: label.trim(),
        synonyms: synonyms.split('\n').map((word) => word.trim()).filter(Boolean),
        ...(link ? { back: back.trim() } : {}) }).then((saved) => { if (saved) { setEditing(false); } });
    }}>
      <label>{t.columns.wording}<input required value={label} onChange={(e) => { setLabel(e.target.value); }} /></label>
      {link && <label>{t.reverseWording}<input required value={back} onChange={(e) => { setBack(e.target.value); }} /></label>}
      <label>{t.synonymLines}<textarea value={synonyms} onChange={(e) => { setSynonyms(e.target.value); }} /></label>
      <Button className="btn-2" type="submit" busy={busy} disabled={!label.trim() || (link && !back.trim())}>{t.saveWording}</Button>
      <Button className="btn-2" disabled={busy} onClick={() => { setEditing(false); }}>{t.cancelWording}</Button>
    </form>;
  }
  return <div className="language-word-actions">
    {row.accepted === null && row.candidates.length > 0 && <>
      {row.candidates.length > 1 && <Select aria-label={t.chooseWording} value={choice} onChange={(e) => { setChoice(e.target.value); }}>
        <option value="">{t.chooseWording}</option>{row.candidates.map((word, index) =>
          <option key={row.candidate_digests[index]} value={row.candidate_digests[index]}>{word.label}</option>)}
      </Select>}
      <Button className="btn-2" disabled={busy || !selected} onClick={() => { void submit({ operation: 'language_accept', language, row: { id: row.id, digest: choice } }); }}>{t.acceptWording}</Button>
      <Button className="btn-2" disabled={busy || !selected} onClick={() => { void submit({ operation: 'language_refuse', language, row: { id: row.id, digest: choice } }); }}>{t.refuseWording}</Button>
    </>}
    <Button className="btn-2" disabled={busy} onClick={() => {
      const seed = row.accepted ?? selected;
      setLabel(seed?.label ?? ''); setBack(seed?.back ?? ''); setSynonyms(seed?.synonyms.join('\n') ?? ''); setEditing(true);
    }}>{t.editWording}</Button>
  </div>;
}
