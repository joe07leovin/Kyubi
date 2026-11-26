// One engine change: review on the view it was made on, apply, then wait for the engine's job.
// Every screen that changes something goes through `useEngineChange`: one place that waits,
// stops when the screen closes, and gives up at the deadline from the engine's settings.
import { useEffect, useRef } from 'react';
import { Refused, Unreachable, type Client } from '../api/client';
import type { ErrorCode, JobHandle } from '../api/types';
import { useEngine } from './engine';
import { en } from '../strings/en';
import { after, DeadlinePassed, sleep } from '../lib/timers';

export type Outcome = { readonly kind: 'done' } | { readonly kind: 'refused'; readonly code: ErrorCode; readonly reason?: string; readonly said?: string | null } | { readonly kind: 'unreachable' };

/** What a refusal says: the engine's own sentence for a stated reason, else the word's. */
export function refusedText(outcome: { readonly code: ErrorCode; readonly said?: string | null }): string {
  return outcome.said ?? en.refused[outcome.code];
}

function failure(error: unknown): Outcome {
  if (error instanceof Refused) { return { kind: 'refused', code: error.code, said: error.said, ...(error.reason === null ? {} : { reason: error.reason }) }; }
  if (error instanceof DeadlinePassed) { return { kind: 'refused', code: 'timeout' }; }
  if (error instanceof Unreachable) { return { kind: 'unreachable' }; }
  return { kind: 'refused', code: 'unavailable' };
}

/** Reads and preparation outside a change report failures through the same outcome. */
export async function operation(run: () => Promise<Outcome>): Promise<Outcome> {
  try {
    return await run();
  } catch (error: unknown) {
    return failure(error);
  }
}

/** Keep the number of acknowledged steps even when a read between them fails. */
export async function sequence<T>(steps: readonly T[], run: (step: T, completed: number) => Promise<Outcome>) {
  let completed = 0;
  const outcome = await operation(async () => {
    for (const step of steps) {
      const result = await run(step, completed);
      if (result.kind !== 'done') { return result; }
      completed += 1;
    }
    return { kind: 'done' };
  });
  return { completed, outcome };
}

/** How one change waits: every `every_ms`, until `deadline_ms`, unless `signal` stops it. */
export interface Waiting {
  readonly signal: AbortSignal;
  readonly every_ms: number;
  readonly deadline_ms: number;
  /** Told how far a running job got (its completed units), when the engine says so. */
  readonly progress?: (completed: number) => void;
}

/** Thrown inside `change` when the screen that asked has closed. */
class Stopped extends Error {}
/** Thrown inside `change` when an answer did not come before the change's deadline. */
class Late extends Error {}

/** `promise`, or `Late` once `deadline` (ms since the epoch) passes, or `Stopped` with the signal:
 * no call in a change waits past its deadline (UX-02), however the network behaves. */
function bounded<T>(promise: Promise<T>, deadline: number, signal: AbortSignal): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const late = after(Math.max(0, deadline - Date.now()), () => { reject(new Late()); });
    const stop = () => { late(); reject(new Stopped()); };
    signal.addEventListener('abort', stop, { once: true });
    promise.then(
      (value) => { late(); signal.removeEventListener('abort', stop); resolve(value); },
      (error: unknown) => { late(); signal.removeEventListener('abort', stop); reject(error instanceof Error ? error : new Error(String(error))); },
    );
  });
}

/**
 * `submit` reviews and applies; the result is the engine's own job, asked about until it ends,
 * the deadline passes (a `timeout` refusal: the job may still finish, the screens show it then),
 * or the signal stops it (`null`: nobody is left to tell). The deadline bounds every call: a
 * review, apply or progress that never answers ends as `timeout` too, and the screens read
 * their views again, so a change that did apply shows as applied.
 */
export async function change(client: Pick<Client, 'progress'>, submit: () => Promise<JobHandle>, waiting: Waiting): Promise<Outcome | null> {
  const deadline = Date.now() + waiting.deadline_ms;
  try {
    waiting.signal.throwIfAborted();
    const job = await bounded(submit(), deadline, waiting.signal);
    for (;;) {
      if (waiting.signal.aborted) { throw new Stopped(); }
      const progress = await bounded(client.progress(job), deadline, waiting.signal).catch((error: unknown) => {
        // The engine no longer knows the job (it restarted): its outcome is not known, which
        // is not a refusal. Said as a timeout: nothing confirmed, look again (audit N06).
        if (error instanceof Refused && error.code === 'not_found') { throw new Late(); }
        throw error;
      });
      if (progress.state === 'complete') { return { kind: 'done' }; }
      if (progress.state === 'failed') { return { kind: 'refused', code: progress.error, ...(progress.reason === undefined ? {} : { reason: progress.reason }) }; }
      if (progress.state === 'running') { waiting.progress?.(progress.completed); }
      if (Date.now() + waiting.every_ms > deadline) { return { kind: 'refused', code: 'timeout' }; }
      await sleep(waiting.every_ms, waiting.signal).catch(() => { throw new Stopped(); });
    }
  } catch (error: unknown) {
    if (error instanceof Stopped || waiting.signal.aborted) { return null; }
    if (error instanceof Late) { return { kind: 'refused', code: 'timeout' }; }
    return failure(error);
  }
}

/**
 * One change from a screen: its outcome, or a promise that never settles once the screen has
 * closed (so nothing after it runs for a screen that is gone).
 */
export function useEngineChange(): (submit: () => Promise<JobHandle>, progress?: (completed: number) => void) => Promise<Outcome> {
  const { client, settings } = useEngine();
  const closed = useRef<AbortController | null>(null);
  useEffect(() => {
    const controller = new AbortController();
    closed.current = controller;
    return () => { controller.abort(); };
  }, []);
  return (submit, progress) => {
    // Before the screen is shown nothing is asked: a change never starts unseen.
    const signal = closed.current?.signal ?? AbortSignal.abort();
    return change(client, submit, { signal, every_ms: settings.refresh_ms, deadline_ms: settings.change_wait_ms, ...(progress === undefined ? {} : { progress }) })
      .then((outcome) => outcome ?? new Promise<Outcome>(() => undefined));
  };
}
