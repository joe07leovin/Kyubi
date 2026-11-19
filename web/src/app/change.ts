// One engine change: review on the view it was made on, apply, then wait for the engine's job.
// Every screen that changes something (a mapping edit, a set-up draft edit) goes through here.
import { Refused, Unreachable, type Client } from '../api/client';
import type { ErrorCode, JobHandle } from '../api/types';

export type Outcome = { readonly kind: 'done' } | { readonly kind: 'refused'; readonly code: ErrorCode } | { readonly kind: 'unreachable' };

/** `submit` reviews and applies; the result is the engine's own job. */
export async function change(client: Client, submit: () => Promise<JobHandle>, wait: () => Promise<void>): Promise<Outcome> {
  try {
    const job = await submit();
    for (;;) {
      const progress = await client.progress(job);
      if (progress.state === 'complete') {
        return { kind: 'done' };
      }
      if (progress.state === 'failed') {
        return { kind: 'refused', code: progress.error };
      }
      await wait();
    }
  } catch (error: unknown) {
    if (error instanceof Refused) {
      return { kind: 'refused', code: error.code };
    }
    if (error instanceof Unreachable) {
      return { kind: 'unreachable' };
    }
    return { kind: 'refused', code: 'unavailable' };
  }
}
