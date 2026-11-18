// The engine as every screen sees it: the client, the engine's screen numbers, and whether
// Kyubi is answering. When it is not, screens drop what they showed: old values are never live.
import { createContext, useCallback, useContext, useEffect, useRef, useState } from 'react';
import { Refused, Unreachable, type Client } from '../api/client';
import type { ErrorCode, ScreenSettings } from '../api/types';

export interface Engine {
  readonly client: Client;
  readonly settings: ScreenSettings;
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
  | { readonly kind: 'ready'; readonly data: T }
  | { readonly kind: 'refused'; readonly code: ErrorCode }
  | { readonly kind: 'unreachable' };

/** Ask now and again every refresh from the engine's settings; `reload` asks at once. */
export function usePoll<T>(load: (client: Client) => Promise<T>, key: string): readonly [Polled<T>, () => void] {
  const engine = useEngine();
  const [state, setState] = useState<Polled<T>>({ kind: 'loading' });
  const [tick, setTick] = useState(0);
  const loader = useRef(load);
  useEffect(() => {
    loader.current = load;
  });
  const { client, settings, answered, lost } = engine;
  useEffect(() => {
    let live = true;
    const ask = () => {
      loader
        .current(client)
        .then((data) => {
          if (live) {
            answered(Date.now());
            setState({ kind: 'ready', data });
          }
        })
        .catch((error: unknown) => {
          if (!live) {
            return;
          }
          if (error instanceof Refused) {
            answered(Date.now());
            setState({ kind: 'refused', code: error.code });
          } else if (error instanceof Unreachable) {
            lost();
            setState({ kind: 'unreachable' });
          } else {
            setState({ kind: 'refused', code: 'unavailable' });
          }
        });
    };
    ask();
    const timer = window.setInterval(ask, settings.refresh_ms);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [client, settings.refresh_ms, answered, lost, key, tick]);
  const reload = useCallback(() => {
    setTick((t) => t + 1);
  }, []);
  return [state, reload];
}
