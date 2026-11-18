// The engine as every screen sees it: the client, the engine's screen numbers, one clock, and
// whether Kyubi is answering. When it is not, screens drop what they showed: old values are
// never live.
import { createContext, useCallback, useContext, useEffect, useRef, useState } from 'react';
import { Refused, Unreachable, type Client } from '../api/client';
import type { ErrorCode, ScreenSettings } from '../api/types';

export interface Engine {
  readonly client: Client;
  readonly settings: ScreenSettings;
  /** The one clock of the page; tests inject a fixed one. */
  readonly now: () => number;
  readonly answered: (at: number) => void;
  readonly lost: () => void;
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

/**
 * Ask now, then again one refresh after each answer (never two calls at once, so a slow
 * Kyubi slows the page down instead of piling calls up). A call still unanswered after the
 * engine's stale time is cancelled and counts as no answer. `reload` asks at once.
 */
export function usePoll<T>(load: Load<T>, key: string): readonly [Polled<T>, () => void] {
  const engine = useEngine();
  const [state, setState] = useState<Polled<T>>({ kind: 'loading' });
  const [tick, setTick] = useState(0);
  const loader = useRef(load);
  useEffect(() => {
    loader.current = load;
  });
  const { client, settings, now, answered, lost } = engine;
  const { refresh_ms: refresh, stale_after_ms: staleAfter } = settings;
  useEffect(() => {
    let live = true;
    let next: number | undefined;
    let call: AbortController | null = null;
    const ask = () => {
      const controller = new AbortController();
      call = controller;
      const giveUp = window.setTimeout(() => {
        controller.abort();
      }, staleAfter);
      loader
        .current(client, controller.signal)
        .then((data) => {
          if (live) {
            const at = now();
            answered(at);
            setState({ kind: 'ready', data, at });
          }
        })
        .catch((error: unknown) => {
          if (!live) {
            return;
          }
          if (error instanceof Refused) {
            answered(now());
            setState({ kind: 'refused', code: error.code });
          } else if (error instanceof Unreachable) {
            lost();
            setState({ kind: 'unreachable' });
          } else {
            setState({ kind: 'refused', code: 'unavailable' });
          }
        })
        .finally(() => {
          window.clearTimeout(giveUp);
          if (live) {
            next = window.setTimeout(ask, refresh);
          }
        });
    };
    ask();
    return () => {
      live = false;
      window.clearTimeout(next);
      call?.abort();
    };
  }, [client, refresh, staleAfter, now, answered, lost, key, tick]);
  const reload = useCallback(() => {
    setTick((t) => t + 1);
  }, []);
  return [state, reload];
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

export function usePages(): Pages {
  const [cursors, setCursors] = useState<readonly (string | null)[]>([null]);
  const next = useCallback((cursor: string) => {
    setCursors((c) => [...c, cursor]);
  }, []);
  const previous = useCallback(() => {
    setCursors((c) => (c.length > 1 ? c.slice(0, -1) : c));
  }, []);
  const first = useCallback(() => {
    setCursors([null]);
  }, []);
  return { after: cursors.at(-1) ?? null, index: cursors.length - 1, next, previous, first };
}
