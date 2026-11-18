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
