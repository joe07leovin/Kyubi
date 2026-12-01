// The engine as every screen sees it: the client, the engine's screen numbers, one clock, and
// whether Kyubi is answering. When it is not, screens drop what they showed: old values are
// never live.
import { createContext, useCallback, useContext, useEffect, useRef, useMemo } from 'react';
import { useIsFetching, useQuery, useQueryClient } from '@tanstack/react-query';
import { useUrlState } from './url';
import { Refused, Unreachable, type Client } from '../api/client';
import type { ErrorCode, ScreenSettings } from '../api/types';
import { queryKeys } from '../api/queryKeys';
import { after } from '../lib/timers';

export interface Engine {
  readonly client: Client;
  readonly settings: ScreenSettings;
  /** The one clock of the page; tests inject a fixed one. */
  readonly now: () => number;
  readonly answered: (at: number) => void;
  readonly lost: () => void;
  /** The engine refused this session (401): it may have been reset; the page asks it again. */
  readonly refused?: (() => void) | undefined;
  /** End this session: forget the token and every cached answer. */
  readonly logout?: (() => void) | undefined;
}

export const EngineContext = createContext<Engine | null>(null);

export function useEngine(): Engine {
  const engine = useContext(EngineContext);
  if (engine === null) {
    throw new Error('useEngine outside the engine provider');
  }
  return engine;
}

export type Polled<T> =
  | { readonly kind: 'loading' }
  /** `at` is when the answer arrived, by the page's clock: ages are measured from it. */
  | { readonly kind: 'ready'; readonly data: T; readonly at: number }
  | { readonly kind: 'refused'; readonly code: ErrorCode }
  | { readonly kind: 'unreachable' };

export type Load<T> = (client: Client, signal: AbortSignal) => Promise<T>;
export interface Reachability { readonly offline: boolean; readonly generation: number; readonly lastAnswer: number | null }
export const reachKey = queryKeys.reach;
const initialReach: Reachability = { offline: false, generation: 0, lastAnswer: null };
export function useReachability(): Reachability {
  const query = useQuery({ queryKey: reachKey, queryFn: () => initialReach, enabled: false, initialData: initialReach });
  return query.data;
}
/** Ask the engine again for every view on the page (Try again): the page stays, nothing reloads. */
export function useAskAgain(): () => void {
  const cache = useQueryClient();
  return useCallback(() => { void cache.invalidateQueries({ queryKey: queryKeys.engine }); }, [cache]);
}
/** One cache entry per exact engine question; all observers share its in-flight request.
 * Query owns refresh, cancellation, stale time and garbage collection; no second poll store. */
/**
 * Whether some part of the page still waits for its first answer from the engine. A part asking
 * again while it shows an answer is not waiting. The page marks itself busy meanwhile, so a
 * screen reader (and a capture) knows the screen is not complete yet.
 */
export function useFirstAnswersPending(): boolean {
  return useIsFetching({ queryKey: queryKeys.engine, predicate: (query) => query.state.data === undefined }) > 0;
}

export function usePoll<T>(load: Load<T>, key: string, enabled = true): readonly [Polled<T>, () => void] {
  const engine = useEngine();
  const cache = useQueryClient();
  const reach = useReachability();
  const loader = useRef(load);
  useEffect(() => { loader.current = load; });
  const query = useQuery({
    queryKey: queryKeys.view(key), enabled,
    retry: false, staleTime: engine.settings.refresh_ms, gcTime: engine.settings.stale_after_ms,
    // An engine that does not have an operation will not have it two seconds later: asked once.
    refetchInterval: (asked: { readonly state: { readonly error: unknown } }) => asked.state.error instanceof Refused && asked.state.error.code === 'unsupported' ? false : engine.settings.refresh_ms,
    refetchOnWindowFocus: false,
    queryFn: async ({ signal }) => {
      const generation = cache.getQueryData<Reachability>(reachKey)?.generation ?? 0;
      const controller = new AbortController();
      const abort = () => { controller.abort(); };
      signal.addEventListener('abort', abort, { once: true });
      const cancelDeadline = after(engine.settings.stale_after_ms, abort);
      try {
        const data = await loader.current(engine.client, controller.signal);
        if (signal.aborted) { throw new Unreachable(); }
        const at = engine.now();
        cache.setQueryData<Reachability>(reachKey, (previous) => previous !== undefined && previous.generation !== generation ? previous : { offline: false, generation, lastAnswer: at });
        engine.answered(at);
        return { data, at, generation };
      } catch (error: unknown) {
        if (error instanceof Refused && error.code === 'unauthorized') { engine.refused?.(); }
        if (!signal.aborted && error instanceof Unreachable) {
          engine.lost();
          cache.setQueryData<Reachability>(reachKey, (previous) => ({ offline: true, generation: (previous?.generation ?? 0) + (previous?.offline === true ? 0 : 1), lastAnswer: previous?.lastAnswer ?? null }));
          cache.removeQueries({ queryKey: queryKeys.engine, type: 'inactive' });
        }
        throw error;
      } finally {
        cancelDeadline();
        signal.removeEventListener('abort', abort);
      }
    },
  });
  const reload = useCallback(() => { void cache.invalidateQueries({ queryKey: queryKeys.view(key) }); }, [cache, key]);
  if (reach.offline || query.error instanceof Unreachable) { return [{ kind: 'unreachable' }, reload]; }
  if (query.error !== null) { return [{ kind: 'refused', code: query.error instanceof Refused ? query.error.code : 'unavailable' }, reload]; }
  if (query.data !== undefined && query.data.generation !== reach.generation) { return [{ kind: 'unreachable' }, reload]; }
  if (query.data === undefined || !enabled) { return [{ kind: 'loading' }, reload]; }
  return [{ kind: 'ready', data: query.data.data, at: query.data.at }, reload];
}

/** Pages through a list by the engine's cursors; only one page is ever held. */
export interface Pages {
  /** Cursor of the page shown; null is the first page. */
  readonly after: string | null;
  /** Zero-based number of the page shown. */
  readonly index: number;
  readonly next: (cursor: string) => void;
  readonly previous: () => void;
  readonly first: () => void;
}

export function usePages(scope = 'page'): Pages {
  const [encoded, setEncoded] = useUrlState(scope);
  const cursors = useMemo<readonly (string | null)[]>(() => encoded === '' ? [null] : [null, ...encoded.split(',').map((value) => { try { return decodeURIComponent(value); } catch { return value; } })], [encoded]);
  const setCursors = useCallback((change: (now: readonly (string | null)[]) => readonly (string | null)[]) => {
    const result = change(cursors);
    setEncoded(result.slice(1).map((cursor) => encodeURIComponent(cursor ?? '')).join(','));
  }, [cursors, setEncoded]);
  const next = useCallback((cursor: string) => {
    setCursors((c) => [...c, cursor]);
  }, [setCursors]);
  const previous = useCallback(() => {
    setCursors((c) => (c.length > 1 ? c.slice(0, -1) : c));
  }, [setCursors]);
  const first = useCallback(() => {
    setEncoded('');
  }, [setEncoded]);
  return { after: cursors.at(-1) ?? null, index: cursors.length - 1, next, previous, first };
}
