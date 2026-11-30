import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { en } from '../strings/en';
import { AskPanel } from './AskPanel';

// Red means a fault (design skill): Ask switched off on purpose is a choice, said plainly.
describe('AskPanel', () => {
  it('says a switched-off Ask plainly, never in the fault colour', () => {
    render(<AskPanel setup={{ ready: false, reason: 'Ask is off', provider: 'off' }} />);
    const why = screen.getByText(en.r2.askWhy('Ask is off'));
    expect(why.className).toBe('help');
    expect(screen.getByRole('link', { name: en.r2.askSetUp })).toBeTruthy();
  });

  it('marks an Ask that was meant to work and cannot as a problem', () => {
    render(<AskPanel setup={{ ready: false, reason: 'the model did not answer', provider: 'local' }} />);
    expect(screen.getByText(en.r2.askWhy('the model did not answer')).className).toBe('field-problem');
  });
});
