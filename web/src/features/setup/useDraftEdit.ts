// One edit to the engine-held set-up draft: review on the draft it was made on, apply, wait for
// the engine's job. A stale draft is loaded again and said so; nothing is kept in the browser.
import { useEffect, useRef, useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import type { SetupDraftView, SetupEdit } from '../../api/types';
import { refusedText, sequence, useEngineChange } from '../../app/change';
import { useEngine } from '../../app/engine';
import { within } from '../../lib/timers';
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
  readonly chain: (edits: readonly SetupEdit[], done: () => void, testRefused?: () => void, kept?: (edit: SetupEdit) => void) => void;
}

export function useDraftEdit(view: SetupDraftView, reload: () => void, askJob: string | null = null): DraftEdit {
  const { client, settings } = useEngine();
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
  /** The cause the engine recorded for the connection these edits tested, if it refused. */
  const testCause = async (edits: readonly SetupEdit[]): Promise<string | null> => {
    const tested = edits.find((e) => e.edit === 'test' || e.edit === 'browse');
    if (tested === undefined || !('id' in tested)) {
      return null;
    }
    try {
      const draft = await within(settings.change_wait_ms, (signal) => client.setupDraft(signal));
      const test = [...draft.draft.sources, ...draft.draft.outputs].find((c) => c.id === tested.id)?.test ?? null;
      return test === null || test.ok || test.cause === null || test.cause === '' ? null : test.cause;
    } catch {
      return null;
    }
  };
  const run = (edits: readonly SetupEdit[], done: () => void, testRefused?: () => void, kept?: (edit: SetupEdit) => void) => {
    const first = edits[0];
    if (busy || first === undefined) {
      return;
    }
    setRunning(edits.at(-1)?.edit ?? null);
    setProblem(null);
    setProgress(null);
    const one = async (on: string, edit: SetupEdit) => {
      const outcome = await engineChange(() => client.reviewSetup(on, edit, askJob).then((review) => client.applySetup(review)), setProgress);
      if (outcome.kind === 'done') { kept?.(edit); }
      return outcome;
    };
    void sequence(edits, async (edit, completed) => {
      if (completed === 0) { return one(view.view, edit); }
      const next = await within(settings.change_wait_ms, (signal) => client.setupDraft(signal));
      if (edit.edit === 'browse' && edits[completed - 1]?.edit === 'test'
        && next.draft.sources.find((source) => source.id === edit.id)?.test?.ok !== true) {
        return { kind: 'refused', code: 'invalid_request' };
      }
      return one(next.view, edit);
    }).then(async ({ outcome, completed }) => {
      if (outcome.kind === 'done') {
        if (current.current !== view.view) {
          done();
        } else {
          waiting.current = { from: view.view, done };
        }
      }
      setRunning(null);
      setProgress(null);
      void cache.invalidateQueries({ queryKey: queryKeys.view('setup_draft') });
      if (outcome.kind === 'done') {
        return;
      }
      if (completed > 0) {
        reload();
        const partial = en.changePartial(completed, edits.length);
        const cause = outcome.kind === 'refused' && outcome.code === 'invalid_request' ? await testCause(edits) : null;
        setProblem(cause === null ? partial : `${partial} ${t.testRefused(cause)}`);
        if (cause !== null) { testRefused?.(); }
        return;
      }
      if (outcome.kind === 'unreachable') {
        setProblem(en.unreachable.title);
        return;
      }
      if (outcome.code === 'conflict') {
        reload();
      }
      // A refused test leaves its cause in the draft ("settings refused: ..."): that is the
      // reason to show, not the general line.
      // A stated reason is said in the engine's own sentence.
      const cause = outcome.code === 'invalid_request' || outcome.code === 'refused' ? await testCause(edits) : null;
      setProblem(outcome.code === 'conflict' ? t.conflict : cause !== null ? t.testRefused(cause) : outcome.code === 'invalid_request' ? t.badValue : refusedText(outcome));
    });
  };
  return { busy, running, progress, problem, clear: () => { setProblem(null); }, submit: (edit, done) => { run([edit], done); }, then: (first, second, done) => { run([first, second], done); }, chain: run };
}
