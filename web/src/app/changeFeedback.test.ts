import { describe, expect, it, vi } from 'vitest';
import { changeProblem } from './changeFeedback';
import { en } from '../strings/en';

describe('Change outcome feedback', () => {
  it('never describes an unconfirmed outcome as a definite refusal with no effects', () => {
    const definite = vi.fn(() => 'Nothing was changed.');
    expect(changeProblem({ kind: 'unconfirmed' }, definite)).toBe(en.changeUnconfirmed);
    expect(definite).not.toHaveBeenCalled();
    expect(en.changeUnconfirmed).toContain('may have happened');
  });

  it('keeps a caller-specific message for a definite refusal', () => {
    const definite = vi.fn(() => 'Not accepted.');
    expect(changeProblem({ kind: 'refused', code: 'try_later' }, definite)).toBe('Not accepted.');
    expect(definite).toHaveBeenCalledWith('try_later');
  });
});
