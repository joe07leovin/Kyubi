import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it } from 'vitest';
import contract from '../../api/contract.json';
import { engineFor, ok } from '../../test/fakeEngine';
import { Languages } from './Languages';

it('opens the first installed pack and counts accepted concepts across groups', async () => {
  window.location.hash = '#/model?tab=languages';
  const { node, fake } = engineFor({ 'look:language_packs': ok(contract.language_packs),
    'look:language_terms': ok(contract.language_terms) }, <Languages />);
  render(node);
  const pack = await screen.findByRole('button', { name: /de/u, pressed: true });
  expect(within(pack).getByText('0 of 3')).toBeTruthy();
  expect(await screen.findByText('Kreiselpumpe')).toBeTruthy();
  expect(fake.calls.map((call) => call.body)).toContainEqual(contract.language_packs_query);
});

it('preserves a missing regional deep link until the user selects an installed pack', async () => {
  window.location.hash = '#/model?tab=languages&language=de-DE';
  const { node, fake } = engineFor({ 'look:language_packs': ok(contract.language_packs),
    'look:language_terms': ok(contract.language_terms) }, <Languages />);
  render(node);
  expect(await screen.findByText('No installed pack for de-DE.')).toBeTruthy();
  expect(fake.calls.some((call) => call.body.operation === 'language_terms')).toBe(false);
  await userEvent.setup().click(screen.getByRole('button', { name: /de/u, pressed: false }));
  expect(await screen.findByText('Kreiselpumpe')).toBeTruthy();
  expect(window.location.hash).toContain('language=de');
});
