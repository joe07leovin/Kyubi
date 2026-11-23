import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it } from 'vitest';
import { Button } from './Button';

/** A button that starts work and stays busy until the work ends (it never ends here). */
function Starter({ onStart }: { readonly onStart: () => void }) {
  const [busy, setBusy] = useState(false);
  return <Button className="btn" busy={busy} onClick={() => { onStart(); setBusy(true); }}>Next</Button>;
}

describe('Button', () => {
  it('while its work runs keeps its label, shows the dial, and a second click does nothing', async () => {
    let started = 0;
    render(<Starter onStart={() => { started += 1; }} />);
    const next = screen.getByRole('button', { name: 'Next' });
    await userEvent.click(next);
    await userEvent.click(next);
    expect(started).toBe(1);
    expect(next.hasAttribute('disabled')).toBe(true);
    expect(next.getAttribute('aria-busy')).toBe('true');
    expect(next.querySelector('.busy-dial')).not.toBeNull();
    expect(next.textContent).toBe('Next');
  });

  it('is an ordinary button when not busy', () => {
    render(<Button className="btn-2">Add</Button>);
    const add = screen.getByRole('button', { name: 'Add' });
    expect(add.hasAttribute('disabled')).toBe(false);
    expect(add.getAttribute('type')).toBe('button');
    expect(add.querySelector('.busy-dial')).toBeNull();
  });
});
