import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import contract from '../../api/contract.json';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, refuse } from '../../test/fakeEngine';
import { AT, learningSample, ruleList, tag, unsure } from '../../test/samples';
import { DecisionsScreen } from './DecisionsScreen';

const d = en.decisions;
const evidence = [{ id: 'requested-start', label: 'Started on request', needs_shift: true }, { id: 'drawing', label: 'Checked against the drawing', needs_shift: false }, { id: 'two-people', label: 'Two people agree', needs_shift: false }];
const view = unsure([
  tag('TT101_PV', { machine: 'press-1', proposed: 'press-1 · temperature', reason: 'the name looks like a temperature', confidence: 'High' }),
  tag('TT102_PV', { machine: 'press-1', proposed: 'press-1 · temperature', reason: 'the name looks like a temperature', confidence: 'Medium' }),
  tag('GAA5/pHValue', { machine: 'GAA5', proposed: '', state: 'unknown', reason: 'No known pattern matched for: Area, Process unit.', unmatched: 'GAA5', missing: ['Area', 'Process unit'], confidence: 'Low' }),
], { evidence });

/** An engine that records every mapping edit and answers each one done. */
function engine(extra = {}) {
  return {
    'look:tag_pattern': ok({ ...contract.tag_pattern, waiting: 3 }),
    'look:unsure': ok(view),
    'look:rules': ok(ruleList),
    '/v1/context/review': ok({ state: 'ready', value: { digest: 'ab'.repeat(32), expires_at_ms: AT, approval_required: false } }),
    '/v1/context/apply': ok({ id: 'change-1' }),
    '/v1/jobs/progress': ok({ state: 'complete', result: null }),
    ...extra,
  };
}

afterEach(() => {
  window.location.hash = '';
});

describe('Decisions', () => {
  it('shows unmatched tag evidence from the installed site ontology', async () => {
    const { node } = engineFor(engine({ 'look:kind_proposals': ok({ total: 1, items: [['Zylotron', 'equipment_classes']] }) }), <DecisionsScreen />);
    render(node);
    const table = await screen.findByRole('table', { name: d.kinds.ontology });
    expect(within(table).getByText('Zylotron')).toBeTruthy();
    expect(within(table).getByText('equipment_classes')).toBeTruthy();
  });

  it('takes naming decisions to the waiting tags in Site', async () => {
    render(engineFor(engine(), <DecisionsScreen />).node);
    expect((await screen.findByRole('link', { name: en.tags.waiting(3) })).getAttribute('href')).toBe('#/site?tab=tags');
  });

  it('lists rule changes waiting for approval, each opening its rule', async () => {
    window.location.hash = '#/decisions?filter=rules';
    render(engineFor(engine(), <DecisionsScreen />).node);
    const open = await screen.findByRole('link', { name: d.openRule });
    expect(open.getAttribute('href')).toBe('#/rules?rule=oil-hot-press-busy&tab=change');
    expect(screen.queryByRole('table', { name: d.names })).toBeNull();
  });

  it('leaves the Rules filter out when this Kyubi does not answer for rules', async () => {
    render(engineFor(engine({ 'look:rules': refuse(400, 'unsupported') }), <DecisionsScreen />).node);
    await screen.findByRole('link', { name: en.tags.waiting(3) });
    const filters = screen.getByRole('group', { name: d.filters });
    expect(within(filters).queryByRole('button', { name: new RegExp(`^${d.kinds.rules}`) })).toBeNull();
  });

  it('approves a model version waiting for approval through a reviewed change, counted with the rest', async () => {
    window.location.hash = '#/decisions?filter=learning';
    const { fake, node } = engineFor(engine({
      'look:learning': ok(learningSample),
      '/v1/learning/review': ok({ state: 'ready', value: { digest: 'cd'.repeat(32), expires_at_ms: AT, approval_required: false } }),
      '/v1/learning/apply': ok({ id: 'change-2' }),
    }), <DecisionsScreen />);
    const { container } = render(node);
    const what = d.version('Energy per machine', en.learning.versionWord(2));
    const approve = await screen.findByRole('button', { name: d.approveOf(what) });
    expect(screen.getByRole('button', { name: d.refuseOf(what) })).toBeTruthy();
    expect(screen.queryByRole('table', { name: d.names })).toBeNull();
    const filters = screen.getByRole('group', { name: d.filters });
    expect(within(filters).getByRole('button', { name: `${d.kinds.learning}2` })).toBeTruthy();
    // Three names, one rule change, one model version and one unclassified reading.
    await waitFor(() => { expect(within(filters).getByRole('button', { name: `${d.all}6` })).toBeTruthy(); });
    fireEvent.click(approve);
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/learning/review')?.body).toEqual({ resource: 'model', candidate: { id: 'energy-per-machine-v2-aa', digest: 'learning-1' }, change: { change: 'approve' } });
    });
    expect(await screen.findByText(d.learningDone)).toBeTruthy();
    expectAccessible(container);
  });

  it('approves a relationship proposed on Model through a reviewed change, counted with the rest', async () => {
    window.location.hash = '#/decisions?filter=relationships';
    // The list empties once decided: the receipt stays.
    let decided = false;
    const { fake, node } = engineFor(engine({
      'look:link_proposals': () => ({ status: 200, body: decided ? { ...contract.link_proposals, items: [], total: 0 } : contract.link_proposals }),
      '/v1/context/apply': () => { decided = true; return { status: 200, body: { id: 'change-1' } }; },
    }), <DecisionsScreen />);
    const { container } = render(node);
    const what = d.link('P-101', 'feeds', 'Tank 2');
    const approve = await screen.findByRole('button', { name: d.approveOf(what) });
    expect(screen.getByRole('button', { name: d.turnDownOf(what) })).toBeTruthy();
    expect(screen.getByText(/the drawing shows the line/u)).toBeTruthy();
    expect(screen.queryByRole('table', { name: d.names })).toBeNull();
    const filters = screen.getByRole('group', { name: d.filters });
    expect(within(filters).getByRole('button', { name: `${d.kinds.relationships}1` })).toBeTruthy();
    fireEvent.click(approve);
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body).toEqual({ resource: 'model', candidate: { id: 'relationships', digest: contract.link_proposals.digest }, relationship: { operation: 'decide_relationship', proposal: 'l1', approve: true } });
    });
    expect(await screen.findByText(d.linkDone)).toBeTruthy();
    await waitFor(() => { expect(screen.queryByRole('button', { name: d.approveOf(what) })).toBeNull(); });
    expect(screen.getByText(d.linkDone)).toBeTruthy();
    expectAccessible(container);
  });

  it('shows each proposed kind with why, which evidence decides it and what it goes against, and what would decide the rest', async () => {
    window.location.hash = '#/decisions?filter=kinds';
    const { container } = render(engineFor(engine({ 'look:machine_kind_proposals': ok(contract.machine_kind_proposals) }), <DecisionsScreen />).node);
    const k = contract.machine_kind_proposals;
    const first = k.items[0];
    const second = k.items[1];
    if (first?.best == null || second === undefined) { throw new Error('the contract has a proposal and an undecided machine'); }
    expect(await screen.findByText(d.kindsWaiting(1))).toBeTruthy();
    expect(within(screen.getByRole('group', { name: d.filters })).getByRole('button', { name: `${d.kinds.kinds}1` })).toBeTruthy();
    const row = screen.getByRole('button', { name: d.setKindOf(first.machine.label, 'pump') }).closest('tr') ?? document.body;
    expect(within(row).getByText(en.list([d.proposes('pump', 92), d.kindNow('tank')]))).toBeTruthy();
    expect(within(row).getByText(new RegExp(d.wonBy.documents ?? '', 'u'))).toBeTruthy();
    expect(within(row).getByText(d.against(first.overruled))).toBeTruthy();
    expect(within(row).getByText(d.next('tank', 31))).toBeTruthy();
    // Nothing decides the second yet: it says what would, and offers no action.
    const undecided = screen.getByText(second.would_decide ?? '').closest('tr') ?? document.body;
    expect(within(undecided).getByText(d.undecided)).toBeTruthy();
    expect(within(undecided).queryByRole('button')).toBeNull();
    expectAccessible(container);
  });

  it('sets a proposed kind after asking how it was checked, and declines one on the view it was shown on', async () => {
    window.location.hash = '#/decisions?filter=kinds';
    const { fake, node } = engineFor(engine({ 'look:machine_kind_proposals': ok(contract.machine_kind_proposals) }), <DecisionsScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: d.setKindOf('P-101', 'pump') }));
    const dialog = screen.getByRole('dialog', { name: d.kindTitle('P-101', 'pump') });
    fireEvent.change(within(dialog).getByLabelText(d.checked), { target: { value: 'drawing' } });
    fireEvent.click(within(dialog).getByRole('button', { name: en.model.confirm }));
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body).toEqual({ resource: 'mapping', candidate: { id: 'mapping', digest: contract.machine_kind_proposals.view }, edit: { edit: 'set_kind', machine: 'n1', kind: 'pump', evidence: 'drawing' } });
    });
    fireEvent.click(await screen.findByRole('button', { name: d.declineKindOf('P-101', 'pump') }));
    await waitFor(() => {
      expect(fake.calls.filter((c) => c.path === '/v1/context/review').at(-1)?.body).toEqual(contract.kind_decline);
    });
    expect(await screen.findByText(d.kindDeclined)).toBeTruthy();
  });

  it('asks to confirm a site rule proposed from confirmed kinds, with where it comes from', async () => {
    window.location.hash = '#/decisions?filter=kinds';
    const kinds = { items: [], total: 0, undecided: 0, rules: [{ contains: 'TK', kind: 'vessel', from: ['tk-201', 'tk-202'] }], view: 'v1', digest: 'k1' };
    const { fake, node } = engineFor(engine({ 'look:machine_kind_proposals': ok(kinds) }), <DecisionsScreen />);
    const { container } = render(node);
    expect(await screen.findByText(d.kindRule('TK', 'vessel'))).toBeTruthy();
    expect(screen.getByText(d.kindRuleFrom(['tk-201', 'tk-202']))).toBeTruthy();
    expectAccessible(container);
    fireEvent.click(screen.getByRole('button', { name: d.confirmRuleOf('TK', 'vessel') }));
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body).toEqual({ resource: 'model', candidate: { id: 'kinds.rule.confirm.TK', digest: 'k1' } });
    });
    expect(await screen.findByText(d.ruleDone)).toBeTruthy();
  });

  it('names a waiting removal as a removal, so nobody approves it as an addition', async () => {
    window.location.hash = '#/decisions?filter=relationships';
    const removal = { ...contract.link_proposals, items: contract.link_proposals.items.map((p) => ({ ...p, remove: true })) };
    const { node } = engineFor(engine({ 'look:link_proposals': ok(removal) }), <DecisionsScreen />);
    render(node);
    expect(await screen.findByRole('button', { name: d.approveOf(d.linkRemoval('P-101', 'feeds', 'Tank 2')) })).toBeTruthy();
    expect(screen.queryByRole('button', { name: d.approveOf(d.link('P-101', 'feeds', 'Tank 2')) })).toBeNull();
  });
});
it.each([true, false])('shows a waiting write only to an eligible approver (%s)', async (approver) => {
  const { node, fake } = engineFor(engine({
    'look:unsure': ok(unsure([])),
    'look:rules': ok({ ...ruleList, items: [] }),
    'look:writes': ok({ ...contract.writes, you_request: !approver, you_approve: approver }),
  }), <DecisionsScreen />);
  render(node);
  await waitFor(() => { expect(fake.calls.some((call) => call.path === '/v1/look')).toBe(true); });
  if (approver) {
    const table = await screen.findByRole('table', { name: d.writeWaiting });
    const link = within(table).getAllByRole('link', { name: d.reviewWrite })[0];
    expect(link?.getAttribute('href')).toMatch(/^#\/site\?tab=writes&write=/u);
    expect(screen.queryByText(d.empty)).toBeNull();
  } else {
    expect(screen.queryByRole('table', { name: d.writeWaiting })).toBeNull();
  }
});
