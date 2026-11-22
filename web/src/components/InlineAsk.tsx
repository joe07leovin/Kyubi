// Ask for one text: a sentence, a Draft button and what became of it. The engine drafts and
// checks; the draft only fills the caller's editor, and nothing is kept until a person saves.
import { useState } from 'react';
import { TextField } from './TextField';

export interface TextDraft {
  readonly busy: boolean;
  readonly said: string | null;
  readonly run: (sentence: string) => void;
}

/** The sentence, its Draft button and the status line. */
export function InlineAsk({ id, label, placeholder, button, ask }: { readonly id: string; readonly label: string; readonly placeholder: string; readonly button: string; readonly ask: TextDraft }) {
  const [sentence, setSentence] = useState('');
  return (
    <div className="ask-line">
      <TextField id={id} label={label} value={sentence} onChange={setSentence} placeholder={placeholder} />
      <button type="button" className="btn-2" disabled={ask.busy || sentence.trim() === ''} onClick={() => { ask.run(sentence); }}>{button}</button>
      {ask.said === null ? null : <p className="help" role="status">{ask.said}</p>}
    </div>
  );
}
