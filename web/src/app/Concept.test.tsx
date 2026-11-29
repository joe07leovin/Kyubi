import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { Concept } from './Concept';
import { engineFor, ok } from '../test/fakeEngine';

describe('Concept', () => {
  it('shows a meaning by its label in the site language, and its key only when the dictionary has none', async () => {
    const { node } = engineFor({
      'look:words': ok({ language: 'de', words: [{ id: 20, group: 'equipment_class', key: 'centrifugal-pump', label: 'Kreiselpumpe' }] }),
    }, <p><Concept value="centrifugal-pump" /> · <Concept value="press" /></p>);
    render(node);
    expect(await screen.findByText(/Kreiselpumpe/u)).toBeTruthy();
    expect(screen.getByText(/press/u)).toBeTruthy();
    expect(screen.queryByText(/centrifugal-pump/u)).toBeNull();
  });
});
