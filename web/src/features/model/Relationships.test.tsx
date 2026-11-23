import { fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import contract from '../../api/contract.json';
import { decode, relationshipsView } from '../../api/decode';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok } from '../../test/fakeEngine';
import { Relationships, boxes } from './Relationships';

const t = en.model.rel;
const view = decode(relationshipsView, contract.relationships);

describe('a machine\'s relationships', () => {
  it('draws what holds it, its parts and a missing must-have, each a button but the missing one', () => {
    const drawn = boxes(view);
    expect(drawn.map((b) => [b.label, b.line])).toEqual([['Line 1', t.partOf], ['Seal S-101', t.hasPart], [t.notFound('flow'), t.mustHave]]);
    expect(drawn.find((b) => b.missing)?.node).toBeNull();
  });

  it('says it in words, checks the kind\'s rules on its signals with Find it, names the tables, and opens a neighbour', async () => {
    let opened = '';
    const { node } = engineFor({ 'look:relationships': ok(view) }, <Relationships machine="n1" open={(id) => { opened = id; }} />);
    const { container } = render(node);
    const words = await screen.findByRole('region', { name: t.inWords });
    expect(within(words).getByText(/centrifugal pump › pump/u)).toBeTruthy();
    const rules = screen.getByRole('region', { name: t.shouldHave('centrifugal pump') });
    expect(within(rules).getByText('PT-101 · bar')).toBeTruthy();
    expect(within(rules).getByRole('link', { name: t.findIt }).getAttribute('href')).toBe('#/site?tab=tags&q=P-101');
    expect(within(rules).getByText(t.noneGood)).toBeTruthy();
    expect(screen.getByRole('region', { name: t.database }).textContent).toContain('part(child → asset, parent → asset)');
    fireEvent.click(screen.getByRole('button', { name: t.openMachine(t.partOf, 'Line 1') }));
    expect(opened).toBe('n2');
    expectAccessible(container);
  });
});
