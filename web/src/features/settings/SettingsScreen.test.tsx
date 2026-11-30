import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, type Handler } from '../../test/fakeEngine';
import { askClaude, askOff } from '../../test/samples';
import { SettingsScreen } from './SettingsScreen';

describe('Settings', () => {
  it('holds who is viewing, the theme and Sign out', async () => {
    let out = false;
    const viewer = { person: 'engineer', role: 'operator', roles: ['observer', 'operator'] };
    const { node } = engineFor({ 'look:viewer': ok(viewer) }, <SettingsScreen />, { logout: () => { out = true; } });
    const { container } = render(node);
    expect(await screen.findByText('engineer')).toBeTruthy();
    expect(screen.getByText('observer')).toBeTruthy();
    expect(screen.getByRole('button', { name: en.settings.light }).getAttribute('aria-pressed')).toBe('true');
    fireEvent.click(screen.getByRole('button', { name: en.settings.logout }));
    expect(out).toBe(true);
    expectAccessible(container);
  });

  it('Ask: says why it is off, sends a Claude key once to be stored, and never shows it', async () => {
    const KEY = 'sk-ant-test-0123456789';
    let setup = askOff;
    const routes: Record<string, Handler> = {
      'look:viewer': ok({ person: 'engineer', role: 'operator', roles: ['operator'] }),
      'look:ask_setup': () => ({ status: 200, body: setup }),
      '/v1/ask/setup/review': ok({ state: 'ready', value: { digest: '12'.repeat(32), expires_at_ms: 1, approval_required: false } }),
      '/v1/ask/setup/apply': () => { setup = askClaude; return { status: 200, body: { id: 'change-1' } }; },
      '/v1/jobs/progress': ok({ state: 'complete', result: null }),
    };
    const { node, fake } = engineFor(routes, <SettingsScreen />);
    const { container } = render(node);
    const ask = await screen.findByRole('group', { name: en.settings.ask.provider });
    expect(screen.getByText('No Ask provider is set up')).toBeTruthy();
    const use = screen.getByRole('button', { name: en.settings.ask.apply });
    expect(use).toHaveProperty('disabled', true);
    fireEvent.click(within(ask).getByLabelText(new RegExp(en.settings.ask.claude)));
    // Claude without a stored key needs one before it can be used.
    expect(use).toHaveProperty('disabled', true);
    const field = screen.getByLabelText(en.settings.ask.key);
    expect(field.getAttribute('type')).toBe('password');
    fireEvent.change(field, { target: { value: KEY } });
    fireEvent.click(use);
    expect(await screen.findByText(en.settings.ask.ready)).toBeTruthy();
    expect(fake.calls.find((c) => c.path === '/v1/ask/setup/review')?.body).toEqual({ view: askOff.view, provider: 'claude', key: KEY });
    expect(fake.calls.find((c) => c.path === '/v1/ask/setup/apply')?.body).toEqual({ digest: '12'.repeat(32), approvals: [] });
    // Stored: the field is empty and the key is nowhere on the page.
    await waitFor(() => { expect(screen.getByLabelText(en.settings.ask.key)).toHaveProperty('value', ''); });
    expect(container.textContent).not.toContain(KEY);
    expect(screen.getByText(en.settings.ask.keyStored)).toBeTruthy();
    expectAccessible(container);
  });
});
