// One edit to the engine-held set-up draft: review on the draft it was made on, apply, wait for
// the engine's job. A stale draft is loaded again and said so; nothing is kept in the browser.
import { useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import type { SetupDraftView, SetupEdit } from '../../api/types';
import { change } from '../../app/change';
import { useEngine } from '../../app/engine';
import { en } from '../../strings/en';

const t = en.setup;

export interface DraftEdit {
  readonly busy: boolean;
  /** Which edit is running, so only its own button says so. */
  readonly running: SetupEdit['edit'] | null;
  /** Why the last edit was not kept, in plain words. */
  readonly problem: string | null;
  readonly clear: () => void;
  readonly submit: (edit: SetupEdit, done: () => void) => void;
  /** Two edits in one action (save, then test): the second is reviewed on the draft the first left. */
  readonly then: (first: SetupEdit, second: SetupEdit, done: () => void) => void;
}

export function useDraftEdit(view: SetupDraftView, reload: () => void): DraftEdit {
  const { client, settings } = useEngine();
  const cache = useQueryClient();
  const [running, setRunning] = useState<SetupEdit['edit'] | null>(null);
  const busy = running !== null;
  const [problem, setProblem] = useState<string | null>(null);
  const run = (edits: readonly SetupEdit[], done: () => void) => {
    if (busy) {
      return;
    }
    setRunning(edits.at(-1)?.edit ?? null);
    setProblem(null);
    const wait = () => new Promise<void>((resolve) => { window.setTimeout(resolve, settings.refresh_ms); });
    const one = (on: string, edit: SetupEdit) => change(client, () => client.reviewSetup(on, edit).then((review) => client.applySetup(review)), wait);
    const all = async () => {
      let on = view.view;
      let last = await one(on, edits[0] ?? { edit: 'site_name', name: '' });
      for (const edit of edits.slice(1)) {
        if (last.kind !== 'done') {
          break;
        }
        // Only this person's own first edit is between the two: its result is the base.
        on = (await client.setupDraft()).view;
        last = await one(on, edit);
      }
      return last;
    };
    void all().then(async (outcome) => {
      await cache.invalidateQueries({ queryKey: ['engine', 'setup_draft'] });
      // The cache tells the screens about the new draft on its next tick; moving on before it
      // lands would open a step the old draft cannot reach yet, and the page would stay put.
      await new Promise<void>((resolve) => { window.setTimeout(resolve); });
      setRunning(null);
      if (outcome.kind === 'done') {
        done();
        return;
      }
      if (outcome.kind === 'unreachable') {
        setProblem(en.unreachable.title);
        return;
      }
      if (outcome.code === 'conflict') {
        reload();
      }
      setProblem(outcome.code === 'conflict' ? t.conflict : outcome.code === 'invalid_request' ? t.badValue : en.refused[outcome.code]);
    });
  };
  return { busy, running, problem, clear: () => { setProblem(null); }, submit: (edit, done) => { run([edit], done); }, then: (first, second, done) => { run([first, second], done); } };
}
