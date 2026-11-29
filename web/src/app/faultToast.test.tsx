import { act, renderHook } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import type { Fault } from '../lib/notifications';
import { useFaultToast } from './faultToast';

// The engine's screen setting, not a page constant: a longer notice stays longer.
const NOTICE_MS = 12_345;
const fault: Fault = { id: 'source', name: 'Press', reason: 'connection refused', since: 0, reaches: '', action: { label: 'Open source', href: '#/site?tab=in' } };

it('announces only a new fault and never keeps its toast over an open panel', () => {
  vi.useFakeTimers();
  const initial: { faults: readonly Fault[]; open: boolean } = { faults: [], open: false };
  const hook = renderHook(({ faults, open }) => useFaultToast(faults, true, open, NOTICE_MS), { initialProps: initial });
  try {
    hook.rerender({ faults: [fault], open: false });
    expect(hook.result.current.fault).toBe(fault);
    hook.rerender({ faults: [fault], open: true });
    expect(hook.result.current.fault).toBeNull();
    hook.rerender({ faults: [fault], open: false });
    expect(hook.result.current.fault).toBeNull();
    const newFault = { ...fault, since: 10 };
    hook.rerender({ faults: [newFault], open: false });
    expect(hook.result.current.fault).toBe(newFault);
    act(() => { vi.advanceTimersByTime(NOTICE_MS - 1); });
    expect(hook.result.current.fault).toBe(newFault);
    act(() => { vi.advanceTimersByTime(1); });
    expect(hook.result.current.fault).toBeNull();
  } finally {
    vi.useRealTimers();
  }
});
