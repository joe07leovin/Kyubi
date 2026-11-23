// One edit to the engine-held set-up draft: review on the draft it was made on, apply, wait for
// the engine's job. A stale draft is loaded again and said so; nothing is kept in the browser.
import { useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import type { SetupDraftView, SetupEdit } from '../../api/types';
import { useEngineChange } from '../../app/change';
import { useEngine } from '../../app/engine';
import { en } from '../../strings/en';
import { queryKeys } from '../../api/queryKeys';

const t = en.setup;

export interface DraftEdit {
  readonly busy: boolean;
  /** Which edit is running, so only its own button says so. */
  readonly running: SetupEdit['edit'] | null;
  /** How far the running test or browse got: null before the engine says, then points found. */
  readonly progress: number | null;
  /** Why the last edit was not kept, in plain words. */
  readonly problem: string | null;
  readonly clear: () => void;
  readonly submit: (edit: SetupEdit, done: () => void) => void;
  /** Two edits in one action (save, then test): the second is reviewed on the draft the first left. */
  readonly then: (first: SetupEdit, second: SetupEdit, done: () => void) => void;
  /** Several edits in order, each on the draft the one before left; stops at the first refused. */
  readonly chain: (edits: readonly SetupEdit[], done: () => void) => void;
}

export function useDraftEdit(view: SetupDraftView, reload: () => void): DraftEdit {
  const { client } = useEngine();
  const engineChange = useEngineChange();
  const cache = useQueryClient();
  const [running, setRunning] = useState<SetupEdit['edit'] | null>(null);
  const busy = running !== null;
  const [problem, setProblem] = useState<string | null>(null);
  const [progress, setProgress] = useState<number | null>(null);
  // A finished edit goes on only once this screen holds the draft it left: the step it opens
  // must be one that draft can reach. Waits for the new draft, never for a timer.
  const waiting = useRef<{ readonly from: string; readonly done: () => void } | null>(null);
  // The draft this screen holds now: a poll can bring the new draft before the edit's job has
  // ended, and the step must then go on at once rather than wait for a change that already came.
  const current = useRef(view.view);
  useEffect(() => { current.current = view.view; }, [view.view]);
  useEffect(() => {
    const next = waiting.current;
    if (next !== null && next.from !== view.view) {
      waiting.current = null;
      next.done();
    }
  }, [view.view]);
  const run = (edits: readonly SetupEdit[], done: () => void) => {
    const first = edits[0];
    if (busy || first === undefined) {
      return;
    }
    setRunning(edits.at(-1)?.edit ?? null);
    setProblem(null);
    setProgress(null);
    const one = (on: string, edit: SetupEdit) => engineChange(() => client.reviewSetup(on, edit).then((review) => client.applySetup(review)), setProgress);
    const all = async () => {
      let on = view.view;
      let last = await one(on, first);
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
      if (outcome.kind === 'done') {
        if (current.current !== view.view) {
          done();
        } else {
          waiting.current = { from: view.view, done };
        }
      }
      await cache.invalidateQueries({ queryKey: queryKeys.view('setup_draft') });
      setRunning(null);
      setProgress(null);
      if (outcome.kind === 'done') {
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
  return { busy, running, progress, problem, clear: () => { setProblem(null); }, submit: (edit, done) => { run([edit], done); }, then: (first, second, done) => { run([first, second], done); }, chain: (edits, done) => { run(edits, done); } };
}
