// One engine change: review on the view it was made on, apply, then wait for the engine's job.
// Every screen that changes something goes through `useEngineChange`: one place that waits,
// stops when the screen closes, and gives up at the deadline from the engine's settings.
import { useEffect, useRef } from 'react';
import { Refused, Unreachable, type Client } from '../api/client';
import type { ErrorCode, JobHandle } from '../api/types';
import { useEngine } from './engine';
import { DeadlinePassed, sleep, within } from '../lib/timers';

export type Outcome = { readonly kind: 'done' } | { readonly kind: 'refused'; readonly code: ErrorCode } | { readonly kind: 'unreachable' };

function failure(error: unknown): Outcome {
  if (error instanceof Refused) { return { kind: 'refused', code: error.code }; }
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

/**
 * `submit` reviews and applies; the result is the engine's own job, asked about until it ends,
 * the deadline passes (a `timeout` refusal: the job may still finish, the screens show it then),
 * or the signal stops it (`null`: nobody is left to tell).
 */
export async function change(client: Pick<Client, 'progress'>, submit: () => Promise<JobHandle>, waiting: Waiting): Promise<Outcome | null> {
  const deadline = Date.now() + waiting.deadline_ms;
  try {
    const job = await submit();
    for (;;) {
      if (waiting.signal.aborted) { throw new Stopped(); }
      const remaining = deadline - Date.now();
      if (remaining <= 0) { return { kind: 'refused', code: 'timeout' }; }
      const progress = await within(remaining, (signal) => client.progress(job, AbortSignal.any([signal, waiting.signal])));
      if (progress.state === 'complete') { return { kind: 'done' }; }
      if (progress.state === 'failed') { return { kind: 'refused', code: progress.error }; }
      if (progress.state === 'running') { waiting.progress?.(progress.completed); }
      if (Date.now() + waiting.every_ms > deadline) { return { kind: 'refused', code: 'timeout' }; }
      await sleep(waiting.every_ms, waiting.signal).catch(() => { throw new Stopped(); });
    }
  } catch (error: unknown) {
    if (error instanceof Stopped || waiting.signal.aborted) { return null; }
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
