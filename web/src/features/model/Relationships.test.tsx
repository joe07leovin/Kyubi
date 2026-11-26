import { fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import contract from '../../api/contract.json';
import { decode, relationshipsView } from '../../api/decode';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, refuse } from '../../test/fakeEngine';
import { Relationships, boxes } from './Relationships';

const t = en.model.rel;
const view = decode(relationshipsView, contract.relationships);

describe('a machine\'s relationships', () => {
  it('shows source ancestry and site kinds in the order returned by the engine', async () => {
    const { node } = engineFor({ 'look:relationships': ok({ ...view, broader: ['Safety equipment'], evidenced_kinds: ['AED', 'Pump'] }) }, <Relationships machine="n1" open={() => undefined} />);
    render(node);
    const words = await screen.findByRole('region', { name: t.inWords });
    expect(within(words).getByText('Safety equipment')).toBeTruthy();
    expect(within(words).getByText(['AED', 'Pump'].join(t.and))).toBeTruthy();
  });

  it('draws what holds it, its parts and a missing must-have, each a button but the missing one', () => {
    const drawn = boxes(view);
    expect(drawn.map((b) => [b.label, b.line])).toEqual([['Line 1', t.partOf], ['Tank 2', 'feeds'], ['Seal S-101', t.hasPart], [t.notFound('flow'), t.mustHave]]);
    expect(drawn.find((b) => b.missing)?.node).toBeNull();
  });

  it('says it in words, checks the kind\'s rules on its signals with Find it, names the tables, and opens a neighbour', async () => {
    let opened = '';
    const { node } = engineFor({ 'look:relationships': ok(view) }, <Relationships machine="n1" open={(id) => { opened = id; }} />);
    const { container } = render(node);
    const words = await screen.findByRole('region', { name: t.inWords });
    expect(within(words).getByText(/centrifugal pump › pump/u)).toBeTruthy();
    // A confirmed relation, in the pack's own words.
    expect(within(words).getByText('feeds')).toBeTruthy();
    expect(within(words).getByRole('button', { name: 'Tank 2' })).toBeTruthy();
    const rules = screen.getByRole('region', { name: t.shouldHave('centrifugal pump') });
    expect(within(rules).getByText('PT-101 · bar')).toBeTruthy();
    expect(within(rules).getByRole('link', { name: t.findIt }).getAttribute('href')).toBe('#/site?tab=tags&q=P-101');
    expect(within(rules).getByText(t.noneGood)).toBeTruthy();
    expect(screen.getByText(t.database).closest('details')?.textContent).toContain('part(child → asset, parent → asset)');
    // The one exception a person can act on, by the diagram, with Find it.
    const around = screen.getByRole('region', { name: t.around('P-101') });
    expect(within(around).getByText(t.exception('P-101', 'flow'))).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: t.openMachine(t.partOf, 'Line 1') }));
    expect(opened).toBe('n2');
    expectAccessible(container);
  });

  it('proposes a relationship from a sentence: read by the engine, proposed with the sentence as why, waiting on Decisions', async () => {
    const { node, fake } = engineFor({
      'look:relationships': ok(view), 'look:link_draft': ok(contract.link_draft), 'look:link_proposals': ok(contract.link_proposals),
      '/v1/context/review': ok(contract.review), '/v1/context/apply': ok({ id: 'change-1' }), '/v1/jobs/progress': ok({ state: 'complete', result: null }),
    }, <Relationships machine="n1" open={() => undefined} />);
    render(node);
    const plate = await screen.findByRole('region', { name: t.change });
    expect(within(plate).getByText(t.changeHelp(['feeds', 'fed by']))).toBeTruthy();
    await userEvent.type(within(plate).getByLabelText(t.say), 'P-101 feeds Tank 2');
    fireEvent.click(within(plate).getByRole('button', { name: t.propose }));
    expect(await within(plate).findByText(t.proposedDone)).toBeTruthy();
    expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body).toEqual({
      resource: 'model', candidate: { id: 'relationships', digest: contract.link_proposals.digest },
      relationship: { operation: 'propose_relationship', from: 'n1', relation: 'feeds', to: 'n5', why: 'P-101 feeds Tank 2' },
    });
  });

  it('requests removal of a confirmed link with a reason and shows the decision receipt', async () => {
    const { node, fake } = engineFor({
      'look:relationships': ok(view), 'look:link_proposals': ok(contract.link_proposals),
      '/v1/context/review': ok(contract.review), '/v1/context/apply': ok({ id: 'remove-1' }),
      '/v1/jobs/progress': ok({ state: 'complete', result: null }),
    }, <Relationships machine="n1" open={() => undefined} />);
    render(node);
    const user = userEvent.setup();
    const link = view.links_out[0];
    if (link === undefined) { throw new Error('Expected a confirmed outgoing link'); }
    await user.click(await screen.findByRole('button', { name: t.removeLink(`${view.machine.label} ${link.word} ${link.node.label}`) }));
    await user.type(screen.getByLabelText(t.removeWhy), 'The line was cut');
    await user.click(screen.getByRole('button', { name: t.remove }));
    expect(await screen.findByText(t.removalWaiting)).toBeTruthy();
    expect(fake.calls.find((call) => call.path === '/v1/context/review')?.body).toEqual({
      resource: 'model', candidate: { id: 'relationships', digest: contract.link_proposals.digest },
      relationship: { operation: 'remove_relationship', from: view.machine.id, relation: link.relation, to: link.node.id, why: 'The line was cut' },
    });
  });

  it('says in plain words why a sentence was not read, and changes nothing', async () => {
    const { node, fake } = engineFor({ 'look:relationships': ok(view), 'look:link_draft': refuse(400, 'invalid_request') }, <Relationships machine="n1" open={() => undefined} />);
    render(node);
    const plate = await screen.findByRole('region', { name: t.change });
    await userEvent.type(within(plate).getByLabelText(t.say), 'P-101 pours into Tank 2');
    fireEvent.click(within(plate).getByRole('button', { name: t.propose }));
    expect(await within(plate).findByText(t.proposeRefused.invalid_request ?? '')).toBeTruthy();
    expect(fake.calls.some((c) => c.path === '/v1/context/review')).toBe(false);
  });
});
