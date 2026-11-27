import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { Select } from './Select';

describe('Select', () => {
  it('is the native select without its arrow, with one chevron beside it', async () => {
    let picked = '';
    render(<><label htmlFor="unit">Unit</label><Select id="unit" value="s" onChange={(e) => { picked = e.target.value; }}><option value="s">s</option><option value="ms">ms</option></Select></>);
    const box = screen.getByRole('combobox', { name: 'Unit' });
    expect(box.classList.contains('select')).toBe(true);
    expect(box.parentElement?.classList.contains('select-box')).toBe(true);
    expect(box.parentElement?.querySelectorAll('.k-icon')).toHaveLength(1);
    expect(box.getAttribute('aria-invalid')).toBeNull();
    expect(box.parentElement?.hasAttribute('data-tone')).toBe(false);
    await userEvent.selectOptions(box, 'ms');
    expect(picked).toBe('ms');
  });

  it('tints a refused choice and keeps extra classes and disabled', () => {
    render(<Select aria-label="Role" className="position-role" invalid disabled><option>a</option></Select>);
    const box = screen.getByRole('combobox', { name: 'Role' });
    expect(box.className).toBe('select position-role');
    expect(box.getAttribute('aria-invalid')).toBe('true');
    expect(box.hasAttribute('disabled')).toBe(true);
    expect(box.parentElement?.getAttribute('data-tone')).toBe('fault');
  });
});
