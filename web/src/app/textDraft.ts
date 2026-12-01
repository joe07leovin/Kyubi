// Start a draft (an Ask), wait for it, then fill the caller's editor with its text. The engine
// drafts and checks; nothing is kept until a person saves.
import { useState } from 'react';
import type { Client } from '../api/client';
import type { JobHandle, SchemaDraftView } from '../api/types';
import type { TextDraft } from '../components/InlineAsk';
import { en } from '../strings/en';
import { useEngine } from './engine';
import { after } from '../lib/timers';

/** A drafted text the caller's `fill` refused: its message is said to the person as it is. */
export class DraftRejected extends Error {}

export interface DraftCalls {
  readonly start: (client: Client, sentence: string) => Promise<JobHandle>;
  readonly draft: (client: Client, job: string) => Promise<SchemaDraftView>;
}

/** Start a draft, wait for it, then `fill` the text; says what happened in the words given. A `fill` that throws `DraftRejected` has its message said. */
export function useTextDraft(calls: DraftCalls, fill: (text: string, job: string) => void, words: { readonly drafting: string; readonly drafted: (provider: string) => string }): TextDraft {
  const { client, settings } = useEngine();
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  return {
    busy,
    said,
    run: (sentence) => {
      setBusy(true);
      setSaid(words.drafting);
      const wait = () => new Promise<void>((resolve) => { after(settings.refresh_ms, resolve); });
      void (async () => {
        try {
          const job = await calls.start(client, sentence);
          for (;;) {
            const draft = await calls.draft(client, job.id);
            if (draft.state === 'ready' && draft.text !== null) {
              fill(draft.text, job.id);
              setSaid(words.drafted(draft.provider ?? ''));
              break;
            }
            if (draft.state === 'failed') {
              setSaid(draft.problem ?? en.refused.unavailable);
              break;
            }
            await wait();
          }
        } catch (error) {
          setSaid(error instanceof DraftRejected ? error.message : en.refused.unavailable);
        }
        setBusy(false);
      })();
    },
  };
}

