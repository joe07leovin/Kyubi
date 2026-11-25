import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it } from 'vitest';
import type { SyntaxView } from '../api/types';
import { byteOfIndex, indexOfByte } from '../lib/bytes';
import { en } from '../strings/en';
import { expectAccessible } from '../test/a11y';
import { engineFor } from '../test/fakeEngine';
import { CheckedText, type Checked } from './CheckedText';

const c = en.checking;
const TEXT = 'When PT-10l is above 6 KPA and PT-205 runs';
/** The engine's reading of TEXT, at byte offsets (all ASCII here). */
const reading: SyntaxView = {
  grammar: 'names-in-text',
  tokens: [],
  diagnostics: [
    { severity: 'error', start: 5, end: 11, message: 'not in this site; did you mean PT-101?', did_you_mean: ['PT-101'], fix: 'PT-101' },
    { severity: 'warning', start: 31, end: 37, message: 'a valid name, not in this site yet: kept as a placeholder', did_you_mean: [], fix: null },
    { severity: 'info', start: 23, end: 26, message: 'the site writes this unit as kPa', did_you_mean: [], fix: 'kPa' },
  ],
  suggestions: [],
  not_shown: 0,
};
const clean: SyntaxView = { ...reading, diagnostics: [] };

function Harness({ initial, onChecked }: { readonly initial: string; readonly onChecked: (c: Checked) => void }) {
  const [value, setValue] = useState(initial);
  return <CheckedText id="t" label="Rule" context="rule" value={value} onChange={setValue} onChecked={onChecked} />;
}

describe('CheckedText', () => {
  it('underlines each finding by its meaning, lists it with its fix, and counts what blocks', async () => {
    let seen: Checked = { errors: 0, notes: 0 };
    const { node } = engineFor({ 'look:syntax_check': (body) => ({ status: 200, body: body.text === TEXT ? reading : clean }) }, <Harness initial={TEXT} onChecked={(x) => { seen = x; }} />);
    const { container } = render(node);
    expect(await screen.findByText('not in this site; did you mean PT-101?')).toBeTruthy();
    const findings = screen.getByRole('list', { name: c.problems });
    expect(container.querySelector('[data-severity="error"]')?.textContent).toBe('PT-10l');
    expect(container.querySelector('[data-severity="warning"]')?.textContent).toBe('PT-205');
    expect(container.querySelector('[data-severity="info"]')?.textContent).toBe('KPA');
    await waitFor(() => { expect(seen).toEqual({ errors: 1, notes: 2 }); });
    // The fix puts the real name in place; the engine then finds nothing.
    await userEvent.setup().click(within(findings).getByRole('button', { name: c.use('PT-101') }));
    expect(screen.getByLabelText<HTMLTextAreaElement>('Rule').value).toBe('When PT-101 is above 6 KPA and PT-205 runs');
    expect(await screen.findByText(c.allFound)).toBeTruthy();
    await waitFor(() => { expect(seen).toEqual({ errors: 0, notes: 0 }); });
    expectAccessible(container);
  });

  it('a new valid name can be kept as a placeholder', async () => {
    const { node } = engineFor({ 'look:syntax_check': () => ({ status: 200, body: reading }) }, <Harness initial={TEXT} onChecked={() => undefined} />);
    render(node);
    await userEvent.setup().click(await screen.findByRole('button', { name: c.keep }));
    expect(screen.getByText(c.kept('PT-205'))).toBeTruthy();
  });

  it('offers the site’s real names for the word at the cursor; Enter takes one', async () => {
    const offered: SyntaxView = { ...clean, suggestions: [{ offer: 'name', insert: 'PT-101', label: 'Pressure, Pump 101 discharge · bar' }, { offer: 'name', insert: 'PT-102', label: 'Pressure, Pump 102 discharge · bar' }] };
    const { node, fake } = engineFor({ 'look:syntax_check': () => ({ status: 200, body: offered }) }, <Harness initial="" onChecked={() => undefined} />);
    render(node);
    const user = userEvent.setup();
    const box = screen.getByLabelText('Rule');
    await user.type(box, 'how fast is pt-1');
    const menu = await screen.findByRole('listbox', { name: c.suggestions });
    expect(within(menu).getByText(c.menu(2))).toBeTruthy();
    expect(within(menu).getByText('Pressure, Pump 102 discharge · bar')).toBeTruthy();
    expect(fake.calls.at(-1)?.body).toMatchObject({ operation: 'syntax_check', context: 'rule', text: 'how fast is pt-1', cursor: 16 });
    await user.keyboard('{ArrowDown}{Enter}');
    expect(screen.getByLabelText<HTMLTextAreaElement>('Rule').value).toBe('how fast is PT-102 ');
  });

  it('does not judge the word being typed until a pause, and writes a name in the site’s own case', async () => {
    const half: SyntaxView = { ...clean, diagnostics: [{ severity: 'warning', start: 12, end: 16, message: 'a valid name, not in this site yet: kept as a placeholder', did_you_mean: [], fix: null }] };
    const named: SyntaxView = { ...clean, tokens: [{ start: 12, end: 18, segment: 'name', text: 'PT-101', meaning: 'Pressure, Pump 101 discharge · bar' }] };
    const { node } = engineFor({ 'look:syntax_check': (body) => ({ status: 200, body: body.text === 'how fast is pt-1' ? half : body.text === 'how fast is pt-101 now' ? named : clean }) }, <Harness initial="" onChecked={() => undefined} />);
    const { container } = render(node);
    const user = userEvent.setup();
    await user.type(screen.getByLabelText('Rule'), 'how fast is pt-1');
    // Mid-word: no line yet.
    await new Promise((r) => { setTimeout(r, 400); });
    expect(container.querySelector('[data-severity]')).toBeNull();
    // After the pause, the word is judged.
    await waitFor(() => { expect(container.querySelector('[data-severity="warning"]')).not.toBeNull(); }, { timeout: 3000 });
    await user.type(screen.getByLabelText('Rule'), '01 now');
    await waitFor(() => { expect(screen.getByLabelText<HTMLTextAreaElement>('Rule').value).toBe('how fast is PT-101 now'); }, { timeout: 3000 });
  });

  it('counts positions in bytes as the engine does', () => {
    const text = 'Tank °C PT-1';
    expect(byteOfIndex(text, text.indexOf('PT'))).toBe(9);
    expect(indexOfByte(text, 9)).toBe(text.indexOf('PT'));
  });
});
