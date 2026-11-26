import { describe, expect, it } from 'vitest';
import type { Progress } from '../api/types';
import { Refused } from '../api/client';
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

  it('ends a review or apply that never answers at the deadline, as a timeout (UX-02)', async () => {
    const never = () => new Promise<{ id: string }>(() => undefined);
    const client = { progress: () => Promise.resolve(running) };
    expect(await change(client, never, { signal: new AbortController().signal, every_ms: 5, deadline_ms: 30 })).toEqual({ kind: 'refused', code: 'timeout' });
  });

  it('ends a progress question that never answers at the deadline, as a timeout (UX-02)', async () => {
    const client = { progress: () => new Promise<Progress>(() => undefined) };
    expect(await change(client, job, { signal: new AbortController().signal, every_ms: 5, deadline_ms: 30 })).toEqual({ kind: 'refused', code: 'timeout' });
  });

  it('a hung call still stops when the screen closes', async () => {
    const closed = new AbortController();
    const never = () => new Promise<{ id: string }>(() => undefined);
    const asked = change({ progress: () => Promise.resolve(running) }, never, { signal: closed.signal, every_ms: 5, deadline_ms: 10_000 });
    closed.abort();
    expect(await asked).toBeNull();
  });

  it('a job the engine no longer knows (it restarted) is not a refusal: its outcome is unknown, said as a timeout (audit N06)', async () => {
    const client = { progress: () => Promise.reject(new Refused('not_found', null)) };
    expect(await change(client, job, { signal: new AbortController().signal, every_ms: 5, deadline_ms: 10_000 })).toEqual({ kind: 'refused', code: 'timeout' });
  });
});
