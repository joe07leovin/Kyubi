import { describe, expect, it } from 'vitest';
import { fakeEngine, ok, refuse, settings } from '../test/fakeEngine';
import { Client, Refused, Unreachable } from './client';
import { ShapeError } from './decode';

describe('Client', () => {
  it('sends the token as a bearer header to the same origin and decodes the answer', async () => {
    const fake = fakeEngine({ 'look:screens': ok(settings) });
    const client = new Client('secret-token', fake.fetcher);
    expect(await client.screens()).toEqual(settings);
    expect(fake.calls[0]?.path).toBe('/v1/look');
    expect(fake.calls[0]?.token).toBe('Bearer secret-token');
  });
  it('turns a refusal into its fixed code', async () => {
    const fake = fakeEngine({ '/v1/context/review': refuse(409, 'conflict') });
    const client = new Client('t', fake.fetcher);
    await expect(client.review('v', { edit: 'confirm', tag: { device: 'd', address: 'a' } })).rejects.toEqual(new Refused('conflict'));
  });
  it('says the engine is unreachable when nothing answers', async () => {
    const fake = fakeEngine({ 'look:sources': () => 'unreachable' });
    await expect(new Client('t', fake.fetcher).sources()).rejects.toBeInstanceOf(Unreachable);
  });
  it('refuses an answer of the wrong shape instead of showing it', async () => {
    const fake = fakeEngine({ 'look:sources': ok({ sources: 'nope' }) });
    await expect(new Client('t', fake.fetcher).sources()).rejects.toBeInstanceOf(ShapeError);
  });
  it('sends an edit on the view it was made on', async () => {
    const fake = fakeEngine({
      '/v1/context/review': ok({ state: 'ready', value: { digest: 'd1', expires_at_ms: 1, approval_required: false } }),
      '/v1/context/apply': ok({ id: 'change-1' }),
      '/v1/jobs/progress': ok({ state: 'complete', result: null }),
    });
    const client = new Client('t', fake.fetcher);
    const review = await client.review('view-1', { edit: 'confirm', tag: { device: 'd', address: 'a' } });
    const job = await client.apply(review);
    expect(await client.progress(job)).toEqual({ state: 'complete' });
    expect(fake.calls[0]?.body).toEqual({
      resource: 'mapping',
      candidate: { id: 'mapping', digest: 'view-1' },
      edit: { edit: 'confirm', tag: { device: 'd', address: 'a' } },
    });
    expect(fake.calls[1]?.body).toEqual({ digest: 'd1', approvals: [] });
  });
});

describe('Client, calls in flight', () => {
  // A door that answers each call only when told, counting how many it holds at once.
  const door = (limit: number) => {
    const held: (() => void)[] = [];
    let most = 0;
    const fetcher = (_input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
      const asked = JSON.parse(String(init?.body)) as { operation?: string };
      const body = asked.operation === 'screens' ? { ...settings, calls_at_once: limit } : { no_such: true };
      return new Promise<Response>((resolve, reject) => {
        const answer = () => { resolve(new Response(JSON.stringify(body), { status: asked.operation === 'screens' ? 200 : 400 })); };
        init?.signal?.addEventListener('abort', () => { reject(new Error('given up')); }, { once: true });
        held.push(answer);
        most = Math.max(most, held.length);
      });
    };
    const answerOne = async () => { held.shift()?.(); await new Promise((r) => { setTimeout(r, 0); }); };
    return { fetcher, held, most: () => most, answerOne };
  };

  it('holds one call at a time until the door has said its number, then never more than that number', async () => {
    const d = door(3);
    const client = new Client('t', d.fetcher);
    const first = client.screens();
    const early = [client.sources().catch(() => 'done'), client.sources().catch(() => 'done')];
    await new Promise((r) => { setTimeout(r, 0); });
    expect(d.held.length).toBe(1);
    await d.answerOne();
    expect((await first).calls_at_once).toBe(3);
    const later = Array.from({ length: 6 }, () => client.sources().catch(() => 'done'));
    await new Promise((r) => { setTimeout(r, 0); });
    expect(d.held.length).toBe(3);
    while (d.held.length > 0) { await d.answerOne(); }
    expect(await Promise.all([...early, ...later])).toEqual(Array.from({ length: 8 }, () => 'done'));
    expect(d.most()).toBe(3);
  });

  it('a call given up while it waits never reaches the door and frees no place it did not hold', async () => {
    const d = door(1);
    const client = new Client('t', d.fetcher);
    const first = client.screens();
    await d.answerOne();
    await first;
    const running = client.sources().catch(() => 'done');
    const stop = new AbortController();
    const waiting = client.sources(stop.signal);
    stop.abort();
    await expect(waiting).rejects.toBeInstanceOf(Unreachable);
    expect(d.held.length).toBe(1);
    await d.answerOne();
    expect(await running).toBe('done');
    const after = client.sources().catch(() => 'done');
    await new Promise((r) => { setTimeout(r, 0); });
    expect(d.held.length).toBe(1);
    await d.answerOne();
    expect(await after).toBe('done');
  });
});
