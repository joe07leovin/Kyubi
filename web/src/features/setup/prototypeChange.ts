// PROTOTYPE (main-work/setup-prototype): one change sent from a person's action to a set-up
// view that only the browser checks' fake answers; the view is read again after it.
import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import type { Client } from '../../api/client';
import { Refused } from '../../api/client';
import { queryKeys } from '../../api/queryKeys';
import { refusedText } from '../../app/change';
import { useEngine } from '../../app/engine';
import { en } from '../../strings/en';

export interface PrototypeChange {
  readonly busy: boolean;
  /** Why the last change was not kept, in plain words. */
  readonly problem: string | null;
  readonly send: (run: (client: Client) => Promise<unknown>, done?: () => void) => void;
}

/** Sends one change, then reads the named view again; says a refusal in plain words. */
export function usePrototypeChange(view: string): PrototypeChange {
  const { client } = useEngine();
  const cache = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const send = (run: (client: Client) => Promise<unknown>, done?: () => void) => {
    setBusy(true);
    setProblem(null);
    run(client).then(() => {
      setBusy(false);
      void cache.invalidateQueries({ queryKey: queryKeys.view(view) });
      done?.();
    }, (error: unknown) => {
      setBusy(false);
      setProblem(error instanceof Refused ? refusedText({ code: error.code, said: error.said }) : en.unreachable.panel);
    });
  };
  return { busy, problem, send };
}
