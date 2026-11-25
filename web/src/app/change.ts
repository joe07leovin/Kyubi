// One engine change: review on the view it was made on, apply, then wait for the engine's job.
// Every screen that changes something goes through `useEngineChange`: one place that waits,
// stops when the screen closes, and gives up at the deadline from the engine's settings.
import { useEffect, useRef } from 'react';
import { Refused, type Client } from '../api/client';
import type { ErrorCode, JobHandle } from '../api/types';
import { useEngine } from './engine';
import { sleep } from '../lib/timers';

export type Outcome = { readonly kind: 'done' } | { readonly kind: 'refused'; readonly code: ErrorCode } | { readonly kind: 'unreachable' } | { readonly kind: 'unconfirmed' };

/** How one change waits: every `every_ms`, until `deadline_ms`, unless `signal` stops it. */
export interface Waiting {
  readonly signal: AbortSignal;
  readonly every_ms: number;
  readonly deadline_ms: number;
}

/** Thrown inside `change` when the screen that asked has closed. */
class Stopped extends Error {}

/**
 * `submit` reviews and applies; the result is the engine's own job, asked about until it ends,
 * the deadline passes (unconfirmed: the job may still finish, the screens show it then),
 * or the signal stops it (`null`: nobody is left to tell).
 */
export async function change(client: Pick<Client, 'progress'>, submit: () => Promise<JobHandle>, waiting: Waiting): Promise<Outcome | null> {
  // AbortSignal is a live getter; re-read it across awaits rather than narrowing it once.
  const closed = () => waiting.signal.aborted;
  if (closed()) { return null; }
  const deadline = Date.now() + waiting.deadline_ms;
  let accepted: JobHandle | null = null;
  try {
    accepted = await submit();
    for (;;) {
      if (closed()) { throw new Stopped(); }
      const progress = await client.progress(accepted);
      if (progress.state === 'complete') { return { kind: 'done' }; }
      if (progress.state === 'failed') { return { kind: 'unconfirmed' }; }
      if (Date.now() + waiting.every_ms > deadline) { return { kind: 'unconfirmed' }; }
      await sleep(waiting.every_ms, waiting.signal).catch(() => { throw new Stopped(); });
    }
  } catch (error: unknown) {
    if (error instanceof Stopped || closed()) { return null; }
    // The HTTP deadline may expire after the engine owns work but before its handle arrives.
    if (accepted === null && error instanceof Refused && error.code !== 'timeout') { return { kind: 'refused', code: error.code }; }
    // A lost handle, progress error or missing response cannot prove no effects occurred.
    return { kind: 'unconfirmed' };
  }
}

/**
 * One change from a screen: its outcome, or a promise that never settles once the screen has
 * closed (so nothing after it runs for a screen that is gone).
 */
export function useEngineChange(): (submit: () => Promise<JobHandle>) => Promise<Outcome> {
  const { client, settings } = useEngine();
  const closed = useRef<AbortController | null>(null);
  useEffect(() => {
    const controller = new AbortController();
    closed.current = controller;
    return () => { controller.abort(); };
  }, []);
  return (submit) => {
    // Before the screen is shown nothing is asked: a change never starts unseen.
    const signal = closed.current?.signal ?? AbortSignal.abort();
    return change(client, submit, { signal, every_ms: settings.refresh_ms, deadline_ms: settings.change_wait_ms })
      .then((outcome) => outcome ?? new Promise<Outcome>(() => undefined));
  };
}
