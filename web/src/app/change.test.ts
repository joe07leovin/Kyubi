import { describe, expect, it } from 'vitest';
import type { Progress } from '../api/types';
import { change } from './change';

const running: Progress = { state: 'running', completed: 0, total: null };
const job = () => Promise.resolve({ id: 'job-1' });

describe('One engine change', () => {
  it('asks about the job until it ends', async () => {
    const answers: Progress[] = [running, running, { state: 'complete' }];
    const client = { progress: () => Promise.resolve(answers.shift() ?? running) };
    expect(await change(client, job, { signal: new AbortController().signal, every_ms: 1, deadline_ms: 1_000 })).toEqual({ kind: 'done' });
  });

  it('gives up at the deadline from the settings with a timeout', async () => {
    let asked = 0;
    const client = { progress: () => { asked += 1; return Promise.resolve(running); } };
    expect(await change(client, job, { signal: new AbortController().signal, every_ms: 5, deadline_ms: 30 })).toEqual({ kind: 'refused', code: 'timeout' });
    expect(asked).toBeLessThan(10);
  });

  it('stops when the screen closes, with nothing to tell', async () => {
    const closed = new AbortController();
    let asked = 0;
    const client = { progress: () => { asked += 1; if (asked === 2) { closed.abort(); } return Promise.resolve(running); } };
    expect(await change(client, job, { signal: closed.signal, every_ms: 5, deadline_ms: 10_000 })).toBeNull();
    expect(asked).toBe(2);
  });

  it('bounds a hung progress request', async () => {
    let requested: AbortSignal | null | undefined;
    const client = { progress: (_job: unknown, signal?: AbortSignal | null) => {
      requested = signal;
      return new Promise<Progress>(() => undefined);
    } };
    expect(await change(client, job, { signal: new AbortController().signal, every_ms: 1, deadline_ms: 25 })).toEqual({ kind: 'refused', code: 'timeout' });
    expect(requested?.aborted).toBe(true);
  });
});
