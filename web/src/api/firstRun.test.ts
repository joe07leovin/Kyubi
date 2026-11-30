import { afterEach, describe, expect, it, vi } from 'vitest';
import bootstrap from './bootstrap.json';
import { finishFirstRun, firstRunState, forgetFirstRun, SETTLED_KEY, signIn } from './firstRun';

describe('first-run discovery', () => {
  afterEach(() => { vi.useRealTimers(); });

  it('accepts a slow reply within the request budget', async () => {
    vi.useFakeTimers();
    let reply: (value: Response) => void = () => undefined;
    const state = firstRunState(() => new Promise((resolve) => { reply = resolve; }));
    await vi.advanceTimersByTimeAsync(bootstrap.request_ms - 1);
    reply(Response.json({ step: 'recovery' }));
    await expect(state).resolves.toBe('recovery');
  });

  it('aborts a hung reply and returns to the starting state', async () => {
    vi.useFakeTimers();
    let signal: AbortSignal | null | undefined;
    const state = firstRunState((_, init) => {
      signal = init.signal;
      return new Promise(() => undefined);
    });
    await vi.advanceTimersByTimeAsync(bootstrap.request_ms);
    await expect(state).resolves.toBe('starting');
    expect(signal?.aborted).toBe(true);
  });

  it('keeps discovery in the starting state after a refusal', async () => {
    await expect(firstRunState(() => Promise.resolve(Response.json({}, { status: 503 })))).resolves.toBe('starting');
  });

  it('does not mistake an unknown step for a setup wizard', async () => {
    await expect(firstRunState(() => Promise.resolve(Response.json({ step: 'garbage' })))).resolves.toBe('starting');
  });

  it('asks once per session once set-up is over: every later page load is answered from the tab', async () => {
    const asked = vi.fn(() => Promise.resolve(new Response(null, { status: 410 })));
    await expect(firstRunState(asked)).resolves.toBe('finished');
    await expect(firstRunState(asked)).resolves.toBe('finished');
    await expect(firstRunState(asked)).resolves.toBe('finished');
    expect(asked).toHaveBeenCalledTimes(1);
  });

  it('asks again after "no wizard here": a door still starting or a proxy may say so', async () => {
    const answers = [new Response(null, { status: 404 }), new Response(null, { status: 501 }), Response.json({ step: 'admin' })];
    const asked = vi.fn(() => Promise.resolve(answers.shift() ?? new Response(null, { status: 410 })));
    await expect(firstRunState(asked)).resolves.toBe('none');
    await expect(firstRunState(asked)).resolves.toBe('none');
    await expect(firstRunState(asked)).resolves.toBe('admin');
    expect(asked).toHaveBeenCalledTimes(3);
  });

  it('asks again once the kept answer is forgotten (the box refused the session; it may be reset)', async () => {
    const answers = [new Response(null, { status: 410 }), Response.json({ step: 'admin' })];
    const asked = vi.fn(() => Promise.resolve(answers.shift() ?? new Response(null, { status: 410 })));
    await expect(firstRunState(asked)).resolves.toBe('finished');
    forgetFirstRun();
    await expect(firstRunState(asked)).resolves.toBe('admin');
    expect(asked).toHaveBeenCalledTimes(2);
  });

  it('keeps asking while the box is starting or in the wizard', async () => {
    const answers = [Response.json({}, { status: 503 }), Response.json({ step: 'admin' }), Response.json({ step: 'admin' })];
    const asked = vi.fn(() => Promise.resolve(answers.shift() ?? new Response(null, { status: 410 })));
    await expect(firstRunState(asked)).resolves.toBe('starting');
    await expect(firstRunState(asked)).resolves.toBe('admin');
    await expect(firstRunState(asked)).resolves.toBe('admin');
    expect(asked).toHaveBeenCalledTimes(3);
  });

  it('finishing the wizard settles the session without asking again', async () => {
    const asked = vi.fn((path: string) => Promise.resolve(path.endsWith('/finish') ? Response.json({}) : Response.json({ step: 'recovery' })));
    await finishFirstRun('token', asked);
    await expect(firstRunState(asked)).resolves.toBe('finished');
    expect(asked).toHaveBeenCalledTimes(1);
  });

  it('asks every time when the browser keeps nothing (private or blocked storage)', async () => {
    const blocked = vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => { throw new Error('blocked'); });
    const refused = vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new Error('blocked'); });
    try {
      const asked = vi.fn(() => Promise.resolve(new Response(null, { status: 410 })));
      await expect(firstRunState(asked)).resolves.toBe('finished');
      await expect(firstRunState(asked)).resolves.toBe('finished');
      expect(asked).toHaveBeenCalledTimes(2);
    } finally {
      blocked.mockRestore();
      refused.mockRestore();
    }
  });

  it('ignores a kept word it does not know and asks', async () => {
    window.sessionStorage.setItem(SETTLED_KEY, 'admin');
    const asked = vi.fn(() => Promise.resolve(Response.json({ step: 'recovery' })));
    await expect(firstRunState(asked)).resolves.toBe('recovery');
    expect(asked).toHaveBeenCalledTimes(1);
  });

  it('a refused password sign-in forgets the kept answer, so the next page load asks again', async () => {
    const answers = [new Response(null, { status: 410 }), Response.json({ error: 'wrong' }, { status: 401 }), Response.json({ step: 'admin' })];
    const asked = vi.fn(() => Promise.resolve(answers.shift() ?? new Response(null, { status: 410 })));
    await expect(firstRunState(asked)).resolves.toBe('finished');
    await expect(signIn('anna', 'nope', asked)).rejects.toThrow();
    await expect(firstRunState(asked)).resolves.toBe('admin');
  });
});
