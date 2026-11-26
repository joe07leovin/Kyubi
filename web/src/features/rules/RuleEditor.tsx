// A new rule written as a sentence (owner-approved docs/designs/name-checking.html): the full-width
// box on the Rules screen, its names checked while typing, Save blocked while a name is red. Saving
// asks Kyubi to draft the rule from the sentence; the draft is reviewed as every draft is.
import { useState } from 'react';
import { CheckedText, type Checked } from '../../app/CheckedText';
import { useDiscardGuard } from '../../app/dirtyDraft';
import { useEngine } from '../../app/engine';
import { useUrlState } from '../../app/url';
import { en } from '../../strings/en';

const c = en.checking;

export function RuleEditor({ primary, onClose }: { readonly primary: boolean; readonly onClose?: (() => void) | undefined }) {
  const { client } = useEngine();
  const [, setJob] = useUrlState('ask');
  const [sentence, setSentence] = useState('');
  const canLeave = useDiscardGuard(sentence !== '');
  const [checked, setChecked] = useState<Checked>({ errors: 0, notes: 0 });
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const blocked = busy || sentence.trim() === '' || checked.errors > 0;
  const save = () => {
    if (blocked) { return; }
    setBusy(true);
    setProblem(null);
    client
      .askStart(sentence.trim(), [])
      .then((handle) => { setJob(handle.id); setSentence(''); onClose?.(); })
      .catch(() => { setProblem(en.rules.ask.failed); })
      .finally(() => { setBusy(false); });
  };
  return (
    <section className="rule-editor" aria-labelledby="rule-editor">
      <div className="rule-editor-head">
        <h2 id="rule-editor">{c.editor}</h2>
        {onClose === undefined ? null : <button type="button" className="linkish" onClick={() => { if (canLeave()) { onClose(); } }}>{c.closeEditor}</button>}
      </div>
      <p className="help">{c.ruleHelp}</p>
      {sentence === '' ? null : <p className="field-problem" role="status">{en.unsaved.indicator}</p>}
      <form onSubmit={(e) => { e.preventDefault(); save(); }}>
        <CheckedText id="rule-text" label={c.ruleLabel} context="rule" value={sentence} onChange={setSentence} onChecked={setChecked} onEnter={save} />
        <div className="rule-editor-foot">
          <p className="help" role="status">{sentence.trim() === '' ? null : checked.errors > 0 ? c.toFix(checked.errors) : checked.notes > 0 ? c.readyNotes : c.ready}</p>
          <button type="submit" className={primary ? 'btn' : 'btn-2 btn-blued'} data-primary={primary ? true : undefined} disabled={blocked}>{busy ? c.saving : c.save}</button>
        </div>
        {problem === null ? null : <p className="field-problem" role="alert">{problem}</p>}
      </form>
    </section>
  );
}
