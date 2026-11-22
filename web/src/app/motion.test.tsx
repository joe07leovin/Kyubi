import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { tokenMs, useLeaving } from './motion';

const BASE_MS = 180;

afterEach(() => { document.documentElement.style.removeProperty('--dur-base'); vi.useRealTimers(); });

describe('motion', () => {
  it('reads a duration token in milliseconds, 0 when unset (reduced motion sets 0ms)', () => {
    expect(tokenMs('--dur-base')).toBe(0);
    document.documentElement.style.setProperty('--dur-base', '0.18s');
    expect(tokenMs('--dur-base')).toBe(BASE_MS);
    document.documentElement.style.setProperty('--dur-base', '0ms');
    expect(tokenMs('--dur-base')).toBe(0);
  });

  it('keeps a closing slide-out for one --dur-base, then lets it go', () => {
    vi.useFakeTimers();
    document.documentElement.style.setProperty('--dur-base', `${String(BASE_MS)}ms`);
    const { result, rerender } = renderHook(({ open }) => useLeaving(open), { initialProps: { open: true } });
    expect(result.current).toBe(false);
    rerender({ open: false });
    expect(result.current).toBe(true);
    act(() => { vi.advanceTimersByTime(BASE_MS); });
    expect(result.current).toBe(false);
  });

  it('closes at once when motion is reduced', () => {
    const { result, rerender } = renderHook(({ open }) => useLeaving(open), { initialProps: { open: true } });
    rerender({ open: false });
    expect(result.current).toBe(false);
  });
});
