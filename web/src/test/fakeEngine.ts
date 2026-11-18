// A fake engine behind the same fetch the client uses; replies are typed engine shapes.
import type { Fetch } from '../api/client';
import type { ScreenSettings } from '../api/types';

export const settings: ScreenSettings = { refresh_ms: 60_000, page_items: 50, stale_after_ms: 15_000 };

export type Handler = (body: Record<string, unknown>) => { status: number; body: unknown } | 'unreachable';

export interface Fake {
  readonly fetcher: Fetch;
  readonly calls: { path: string; body: Record<string, unknown>; token: string | null }[];
}

export function fakeEngine(routes: Record<string, Handler>): Fake {
  const calls: Fake['calls'] = [];
  const fetcher: Fetch = (path, init) => {
    const parsed: unknown = JSON.parse(typeof init.body === 'string' ? init.body : '{}');
    const body: Record<string, unknown> = typeof parsed === 'object' && parsed !== null ? { ...parsed } : {};
    const headers = new Headers(init.headers);
    calls.push({ path, body, token: headers.get('Authorization') });
    const key = path === '/v1/look' ? `look:${String(body.operation)}` : path;
    const handler = routes[key] ?? (() => ({ status: 501, body: { error: 'unsupported', message: '' } }));
    const reply = handler(body);
    if (reply === 'unreachable') {
      return Promise.reject(new TypeError('Failed to fetch'));
    }
    return Promise.resolve(new Response(JSON.stringify(reply.body), { status: reply.status }));
  };
  return { fetcher, calls };
}

export const ok = (body: unknown) => () => ({ status: 200, body });
export const refuse = (status: number, error: string) => () => ({ status, body: { error, message: error } });
