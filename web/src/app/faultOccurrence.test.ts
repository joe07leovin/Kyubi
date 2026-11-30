// An output's fault is told apart from its later stops by the engine's start of each one
// (down_since_ms): closing the banner on one stop never hides the next.
import { describe, expect, it } from 'vitest';
import { faultKeys, faultsDismissed } from '../components/FaultBanner';
import type { Fault, NotificationState } from '../lib/notifications';
import { outputFault } from './Faults';

const AT = 1_763_400_000_000;
const open = (...faults: readonly Fault[]): NotificationState => ({ kind: 'faults', faults });

describe('an output that stops again', () => {
  it('shows an output again when it stops again later, by the start the engine gives each stop', () => {
    const first = outputFault('lake', 'refused', false, { down_since_ms: AT });
    const closed = faultKeys(open(first));
    expect(faultsDismissed(open(outputFault('lake', 'refused', false, { down_since_ms: AT })), closed)).toBe(true);
    // It delivered in between and stopped again: the engine gives the new stop its own start.
    expect(faultsDismissed(open(outputFault('lake', 'refused', false, { down_since_ms: AT + 60_000 })), closed)).toBe(false);
    // A hold is the same: each hold has its own start.
    const held = faultKeys(open(outputFault('lake', 'contract broken', true, { down_since_ms: AT })));
    expect(faultsDismissed(open(outputFault('lake', 'contract broken', true, { down_since_ms: AT + 5_000 })), held)).toBe(false);
  });

  it('keeps no time when the engine has none', () => {
    expect(outputFault('lake', 'refused', false, undefined).since).toBeNull();
  });
});
