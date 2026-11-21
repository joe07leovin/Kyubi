import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok } from '../../test/fakeEngine';
import { SettingsScreen } from './SettingsScreen';

describe('Settings', () => {
  it('holds who is viewing, the theme and Log out', async () => {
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
});
