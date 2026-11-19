// A mapping change: review on the view it was made on, apply, then wait for the engine's job.
import { Refused, Unreachable, type Client } from '../../api/client';
import type { ErrorCode, MappingEdit } from '../../api/types';

export type Outcome = { readonly kind: 'done' } | { readonly kind: 'refused'; readonly code: ErrorCode } | { readonly kind: 'unreachable' };

export async function change(client: Client, view: string, edit: MappingEdit, wait: () => Promise<void>): Promise<Outcome> {
  try {
    const review = await client.review(view, edit);
    const job = await client.apply(review);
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
