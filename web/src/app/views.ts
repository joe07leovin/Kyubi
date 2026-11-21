// What a person chose to see in a view (signals and range), kept per viewer beside the other
// viewer preferences (preferences.ts): same browser profile and origin, never a token.
import { useEffect, useState } from 'react';
import type { SignalRef } from '../api/types';

const KEY = 'kyubi.viewer.views.v1';
/** Most signals a saved view keeps: the trend read side's per-query limit. */
export const MAX_SIGNALS = 8;

export interface KeptView {
  readonly signals: readonly SignalRef[];
  readonly range_ms: number;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isRef = (v: unknown): v is SignalRef => isRecord(v) && typeof v.source === 'string' && typeof v.address === 'string';

function read(fallback: KeptView): KeptView {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    if (!isRecord(value)) { return fallback; }
    const { signals, range_ms: range } = value;
    return {
      signals: Array.isArray(signals) ? signals.filter(isRef).slice(0, MAX_SIGNALS) : fallback.signals,
      range_ms: typeof range === 'number' && Number.isFinite(range) && range > 0 ? range : fallback.range_ms,
    };
  } catch { return fallback; }
}

export function useKeptView(fallback: KeptView): readonly [KeptView, (change: (old: KeptView) => KeptView) => void] {
  const [view, set] = useState(() => read(fallback));
  useEffect(() => { try { localStorage.setItem(KEY, JSON.stringify(view)); } catch { /* A private browser still works for this visit. */ } }, [view]);
  return [view, set] as const;
}
