// Ask for one text: a sentence, a Draft button and what became of it. The engine drafts and
// checks; the draft only fills the caller's editor, and nothing is kept until a person saves.
import { useState } from 'react';
import type { JobHandle, SchemaDraftView } from '../api/types';
import type { Client } from '../api/client';
import { useEngine } from '../app/engine';
import { en } from '../strings/en';
import { TextField } from './TextField';

export interface TextDraft {
  readonly busy: boolean;
  readonly said: string | null;
  readonly run: (sentence: string) => void;
}

export interface DraftCalls {
  readonly start: (client: Client, sentence: string) => Promise<JobHandle>;
  readonly draft: (client: Client, job: string) => Promise<SchemaDraftView>;
}

/** Start a draft, wait for it, then `fill` the text; says what happened in the words given. */
export function useTextDraft(calls: DraftCalls, fill: (text: string) => void, words: { readonly drafting: string; readonly drafted: (provider: string) => string }): TextDraft {
  const { client, settings } = useEngine();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  return {
    busy,
    said,
    run: (sentence) => {
      setBusy(true);
      setSaid(words.drafting);
      const wait = () => new Promise<void>((resolve) => { window.setTimeout(resolve, settings.refresh_ms); });
      void (async () => {
        try {
          const job = await calls.start(client, sentence);
          for (;;) {
            const draft = await calls.draft(client, job.id);
            if (draft.state === 'ready' && draft.text !== null) {
              fill(draft.text);
              setSaid(words.drafted(draft.provider ?? ''));
              break;
            }
            if (draft.state === 'failed') {
              setSaid(draft.problem ?? en.refused.unavailable);
              break;
            }
            await wait();
          }
        } catch {
          setSaid(en.refused.unavailable);
        }
        setBusy(false);
      })();
    },
  };
}

/** The sentence, its Draft button and the status line. */
export function AskLine({ id, label, placeholder, button, ask }: { readonly id: string; readonly label: string; readonly placeholder: string; readonly button: string; readonly ask: TextDraft }) {
  const [sentence, setSentence] = useState('');
  return (
    <div className="ask-line">
      <TextField id={id} label={label} value={sentence} onChange={setSentence} placeholder={placeholder} />
      <button type="button" className="btn-2" disabled={ask.busy || sentence.trim() === ''} onClick={() => { ask.run(sentence); }}>{button}</button>
      {ask.said === null ? null : <p className="help" role="status">{ask.said}</p>}
    </div>
  );
}
