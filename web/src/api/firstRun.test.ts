import { afterEach, describe, expect, it, vi } from 'vitest';
import bootstrap from './bootstrap.json';
import { firstRunState } from './firstRun';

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
});
