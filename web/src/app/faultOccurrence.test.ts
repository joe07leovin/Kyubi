// A fault is told apart from its later occurrences by the engine's start of each one (a
// source's or an output's down_since_ms, a held contract's paused_since_ms): closing the banner
// on one never hides the next.
import { describe, expect, it } from 'vitest';
import { faultKeys, faultsDismissed } from '../components/FaultBanner';
import type { Fault, NotificationState } from '../lib/notifications';
import { outputFault, sourceFault } from './Faults';

const AT = 1_763_400_000_000;
const open = (...faults: readonly Fault[]): NotificationState => ({ kind: 'faults', faults });

describe('a fault that happens again', () => {
  it('shows an output again when it stops again later, by the start the engine gives each stop', () => {
    const first = outputFault('lake', 'refused', false, AT);
    const closed = faultKeys(open(first));
    expect(faultsDismissed(open(outputFault('lake', 'refused', false, AT)), closed)).toBe(true);
    // It delivered in between and stopped again: the engine gives the new stop its own start.
    expect(faultsDismissed(open(outputFault('lake', 'refused', false, AT + 60_000)), closed)).toBe(false);
  });

  it('shows an output never confirmed again once it is opened again, by when it opened', () => {
    const cause = 'No destination-confirmed position observed';
    const closed = faultKeys(open(outputFault('lake', cause, false, AT)));
    expect(faultsDismissed(open(outputFault('lake', cause, false, AT)), closed)).toBe(true);
    expect(faultsDismissed(open(outputFault('lake', cause, false, AT + 1_000)), closed)).toBe(false);
  });

  it('shows a hold for signing again when the engine holds it again, by the start of each hold', () => {
    const reason = 'lake was signed on an older form: sign it again';
    const held = faultKeys(open(outputFault('lake', reason, true, AT)));
    expect(faultsDismissed(open(outputFault('lake', reason, true, AT)), held)).toBe(true);
    expect(faultsDismissed(open(outputFault('lake', reason, true, AT + 5_000)), held)).toBe(false);
  });

  it('shows a source again when it goes down again, by the start of each outage', () => {
    const down = (since: number) => sourceFault({ source: 'press', state: 'retrying', cause: 'refused', down_since_ms: since }, ['lake']);
    expect(down(AT).since).toBe(AT);
    const closed = faultKeys(open(down(AT)));
    expect(faultsDismissed(open(down(AT)), closed)).toBe(true);
    expect(faultsDismissed(open(down(AT + 60_000)), closed)).toBe(false);
  });
});
