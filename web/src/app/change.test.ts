import { describe, expect, it } from 'vitest';
import type { Progress } from '../api/types';
import { change } from './change';
import { Refused, Unreachable } from '../api/client';

const running: Progress = { state: 'running', completed: 0, total: null };
const job = () => Promise.resolve({ id: 'job-1' });

describe('One engine change', () => {
  it('asks about the job until it ends', async () => {
    const answers: Progress[] = [running, running, { state: 'complete' }];
    const client = { progress: () => Promise.resolve(answers.shift() ?? running) };
    expect(await change(client, job, { signal: new AbortController().signal, every_ms: 1, deadline_ms: 1_000 })).toEqual({ kind: 'done' });
  });

  it('leaves the outcome unconfirmed at the deadline from the settings', async () => {
    let asked = 0;
    const client = { progress: () => { asked += 1; return Promise.resolve(running); } };
    expect(await change(client, job, { signal: new AbortController().signal, every_ms: 5, deadline_ms: 30 })).toEqual({ kind: 'unconfirmed' });
    expect(asked).toBeLessThan(10);
  });

  it('does not submit a change for a screen that has already closed', async () => {
    const closed = new AbortController(); closed.abort();
    let submitted = 0;
    expect(await change({ progress: () => Promise.resolve(running) }, () => { submitted += 1; return job(); }, { signal: closed.signal, every_ms: 1, deadline_ms: 100 })).toBeNull();
    expect(submitted).toBe(0);
  });

  it('keeps an accepted job unconfirmed when progress is missing or disconnected, without resubmitting', async () => {
    for (const error of [new Refused('not_found'), new Unreachable()]) {
      let submitted = 0;
      const result = await change({ progress: () => Promise.reject(error) }, () => { submitted += 1; return job(); }, { signal: new AbortController().signal, every_ms: 1, deadline_ms: 100 });
      expect(result).toEqual({ kind: 'unconfirmed' });
      expect(submitted).toBe(1);
    }
  });

  it('does not infer absence of effects from a failed worker or a lost submission response', async () => {
    const waiting = { signal: new AbortController().signal, every_ms: 1, deadline_ms: 100 };
    expect(await change({ progress: () => Promise.resolve({ state: 'failed', error: 'unavailable' }) }, job, waiting)).toEqual({ kind: 'unconfirmed' });
    expect(await change({ progress: () => Promise.resolve(running) }, () => Promise.reject(new Unreachable()), waiting)).toEqual({ kind: 'unconfirmed' });
  });

  it('preserves a definite pre-acceptance refusal', async () => {
    expect(await change({ progress: () => Promise.resolve(running) }, () => Promise.reject(new Refused('try_later')), { signal: new AbortController().signal, every_ms: 1, deadline_ms: 100 })).toEqual({ kind: 'refused', code: 'try_later' });
  });

  it('keeps a typed submission timeout unconfirmed even without a received handle', async () => {
    let submitted = 0;
    let effects = 0;
    const submit = () => {
      submitted += 1;
      effects += 1;
      return Promise.reject(new Refused('timeout'));
    };
    expect(await change({ progress: () => Promise.resolve(running) }, submit, { signal: new AbortController().signal, every_ms: 1, deadline_ms: 100 })).toEqual({ kind: 'unconfirmed' });
    expect(submitted).toBe(1);
    expect(effects).toBe(1);
  });

  it('stops when the screen closes, with nothing to tell', async () => {
    const closed = new AbortController();
    let asked = 0;
    const client = { progress: () => { asked += 1; if (asked === 2) { closed.abort(); } return Promise.resolve(running); } };
    expect(await change(client, job, { signal: closed.signal, every_ms: 5, deadline_ms: 10_000 })).toBeNull();
    expect(asked).toBe(2);
  });

  it('ends a review or apply that never answers at the deadline, unconfirmed (UX-02, N06)', async () => {
    const never = () => new Promise<{ id: string }>(() => undefined);
    const client = { progress: () => Promise.resolve(running) };
    expect(await change(client, never, { signal: new AbortController().signal, every_ms: 5, deadline_ms: 30 })).toEqual({ kind: 'unconfirmed' });
  });

  it('ends a progress question that never answers at the deadline, unconfirmed (UX-02, N06)', async () => {
    const client = { progress: () => new Promise<Progress>(() => undefined) };
    expect(await change(client, job, { signal: new AbortController().signal, every_ms: 5, deadline_ms: 30 })).toEqual({ kind: 'unconfirmed' });
  });

  it('a hung call still stops when the screen closes', async () => {
    const closed = new AbortController();
    const never = () => new Promise<{ id: string }>(() => undefined);
    const asked = change({ progress: () => Promise.resolve(running) }, never, { signal: closed.signal, every_ms: 5, deadline_ms: 10_000 });
    closed.abort();
    expect(await asked).toBeNull();
  });
});
