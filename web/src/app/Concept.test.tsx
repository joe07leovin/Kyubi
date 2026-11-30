import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { Concept } from './Concept';
import { engineFor, ok } from '../test/fakeEngine';

const words = {
  language: 'de',
  version: 'v1',
  words: [
    { id: 20, group: 'equipment_class', key: 'centrifugal-pump', label: 'Kreiselpumpe' },
    { id: 151, group: 'signal_property', key: 'level', label: 'Füllstand' },
    { id: 152, group: 'equipment_class', key: 'level', label: 'Niveaugeber' },
  ],
  next: null,
};

describe('Concept', () => {
  it('shows a meaning by its label in the site language, and its key only when the dictionary has none', async () => {
    const { node } = engineFor({
      'look:words': ok(words),
    }, <p><Concept value="centrifugal-pump" /> · <Concept value="press" /></p>);
    render(node);
    expect(await screen.findByText(/Kreiselpumpe/u)).toBeTruthy();
    expect(screen.getByText(/press/u)).toBeTruthy();
    expect(screen.queryByText(/centrifugal-pump/u)).toBeNull();
  });

  it('holds labels by number: a number or #n reads its own word, a key two kinds share stays as written', async () => {
    const { node } = engineFor({
      'look:words': ok(words),
    }, <p><Concept value={151} /> / <Concept value="#152" /> / <Concept value="level" /></p>);
    render(node);
    expect(await screen.findByText(/Füllstand \/ Niveaugeber \/ level/u)).toBeTruthy();
  });
});
