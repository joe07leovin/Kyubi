// The visualiser's side of contract visualiser-v1: say ready, take the theme, ask for the data
// declared, and receive it. Only messages from the hosting screen (the parent window) count.
import type { ReadingView, TrendView } from '../../src/api/types';
import { CONTRACT, type SignalLabel, type Take } from '../../src/visualisers/contract';

export interface Data {
  readonly take: Take;
  readonly signals: readonly SignalLabel[];
  readonly from_ms: number;
  readonly to_ms: number;
  readonly now_ms: number;
  readonly trend: TrendView | null;
  readonly readings: readonly ReadingView[];
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const isLabel = (v: unknown): v is SignalLabel => isRecord(v) && typeof v.source === 'string' && typeof v.address === 'string' && typeof v.label === 'string' && (v.unit === null || typeof v.unit === 'string');
const isBucket = (v: unknown): v is TrendView['series'][number]['buckets'][number] => Array.isArray(v) && v.every((n) => typeof n === 'number' && Number.isFinite(n));
const isTrend = (v: unknown): v is TrendView => isRecord(v) && Array.isArray(v.series) && v.series.every((s) => isRecord(s) && isRecord(s.signal) && typeof s.width_ms === 'number' && Array.isArray(s.buckets) && s.buckets.every(isBucket));
const isReading = (v: unknown): v is ReadingView => isRecord(v) && typeof v.point === 'string';
const number = (v: unknown): number => typeof v === 'number' && Number.isFinite(v) ? v : 0;

export function connect(takes: readonly Take[], onData: (data: Data) => void, onRefused: (reason: string) => void): void {
  window.addEventListener('message', (event: MessageEvent) => {
    const message: unknown = event.data;
    if (event.source !== window.parent || !isRecord(message) || message.kyubi !== CONTRACT) { return; }
    if (message.type === 'init' && isRecord(message.theme)) {
      for (const [name, value] of Object.entries(message.theme)) {
        if (/^--[a-z0-9-]+$/.test(name) && typeof value === 'string') { document.documentElement.style.setProperty(name, value); }
      }
      takes.forEach((take, request) => { window.parent.postMessage({ kyubi: CONTRACT, type: 'request', request, take }, '*'); });
    } else if (message.type === 'data' && Array.isArray(message.signals) && message.signals.every(isLabel)) {
      const take = takes.find((t) => t === message.take);
      if (take === undefined) { return; }
      const payload: unknown = message.data;
      const items: unknown = isRecord(payload) ? payload.items : null;
      onData({
        take, signals: message.signals, from_ms: number(message.from_ms), to_ms: number(message.to_ms), now_ms: number(message.now_ms),
        trend: isTrend(payload) ? payload : null,
        readings: Array.isArray(items) ? items.filter(isReading) : [],
      });
    } else if (message.type === 'refused' && typeof message.reason === 'string') {
      onRefused(message.reason);
    }
  });
  window.parent.postMessage({ kyubi: CONTRACT, type: 'ready' }, '*');
}
