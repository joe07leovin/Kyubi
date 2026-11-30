import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { en } from '../strings/en';
import { FaultBanner } from './FaultBanner';

describe('fault banner', () => {
  it('Try again asks the engine again (the page stays)', () => {
    const retry = vi.fn();
    render(<FaultBanner state={{ kind: 'offline', lastAnswer: null }} now={0} onRetry={retry} />);
    fireEvent.click(screen.getByRole('button', { name: en.r3.retry }));
    expect(retry).toHaveBeenCalledTimes(1);
  });

  it('names a held output without saying it stopped, its reason in the detail and the list', () => {
    const fault = { id: 'output:db', name: 'db', reason: en.r3.heldBecause('map no longer fits'), held: true, since: null, reaches: en.r3.outputReaches('db'), action: { label: en.r2.openOutputs, href: '#/site?tab=out' } };
    render(<FaultBanner state={{ kind: 'faults', faults: [fault, { ...fault, id: 'output:b', name: 'b' }] }} now={0} />);
    const banner = screen.getByRole('alert');
    expect(banner.textContent).toContain(en.r3.heldBecause('map no longer fits'));
    expect(banner.textContent).not.toContain(en.r3.stoppedAt('db'));
    fireEvent.click(screen.getByRole('button', { name: en.r3.more(1, 2, 0) }));
    expect(screen.getByRole('listitem').textContent).toBe(`b${en.r3.colon}${en.r3.heldBecause('map no longer fits')}`);
  });
});
