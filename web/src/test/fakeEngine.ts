// A fake engine behind the same fetch the client uses; replies are typed engine shapes.
// `engineFor` puts a screen under it, with the page's one clock fixed.
import { createElement, type ReactNode } from 'react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { Client, type Fetch } from '../api/client';
import type { ScreenSettings } from '../api/types';
import { EngineContext, type Engine } from '../app/engine';
import { NOW } from './samples';

export const settings: ScreenSettings = { refresh_ms: 60_000, page_items: 50, stale_after_ms: 15_000, change_wait_ms: 600_000, card_values: 12, calls_at_once: 4, notice_ms: 8_000, confirm_tags: 100 };

/** `hang`: the call is never answered until the page gives up on it. */
export type Handler = (body: Record<string, unknown>) => { status: number; body: unknown } | 'unreachable' | 'hang';

export interface Fake {
  readonly fetcher: Fetch;
  readonly calls: { path: string; method: string; body: Record<string, unknown>; token: string | null }[];
}

export function fakeEngine(routes: Record<string, Handler>): Fake {
  const calls: Fake['calls'] = [];
  const fetcher: Fetch = (path, init) => {
    const parsed: unknown = JSON.parse(typeof init.body === 'string' ? init.body : '{}');
    const body: Record<string, unknown> = typeof parsed === 'object' && parsed !== null ? { ...parsed } : {};
    const headers = new Headers(init.headers);
    calls.push({ path, method: init.method ?? 'GET', body, token: headers.get('Authorization') });
    const key = path === '/v1/look' ? `look:${String(body.operation)}` : path;
    const handler = routes[key] ?? (() => ({ status: 501, body: { error: 'unsupported', message: '' } }));
    const reply = handler(body);
    if (reply === 'unreachable') {
      return Promise.reject(new TypeError('Failed to fetch'));
    }
    if (reply === 'hang') {
      return new Promise((_, reject) => {
        init.signal?.addEventListener('abort', () => {
          reject(new DOMException('aborted', 'AbortError'));
        });
      });
    }
    return Promise.resolve(new Response(JSON.stringify(reply.body), { status: reply.status }));
  };
  return { fetcher, calls };
}

export const ok = (body: unknown) => () => ({ status: 200, body });
export const refuse = (status: number, error: string) => () => ({ status, body: { error, message: error } });

/** A screen under the fake engine, with the clock fixed at NOW. */
export function engineFor(
  routes: Record<string, Handler>,
  children: ReactNode,
  overrides: Partial<Pick<Engine, 'settings' | 'lost' | 'now' | 'logout'>> = {},
): { fake: Fake; node: ReactNode } {
  const fake = fakeEngine(routes);
  const engine: Engine = {
    client: new Client('t', fake.fetcher),
    settings,
    now: () => NOW,
    answered: () => undefined,
    lost: () => undefined,
    ...overrides,
  };
  return { fake, node: createElement(QueryClientProvider, { client: new QueryClient() }, createElement(EngineContext.Provider, { value: engine }, children)) };
}
