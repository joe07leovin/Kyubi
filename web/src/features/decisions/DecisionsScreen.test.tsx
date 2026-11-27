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

  it.each([{ accepted: evidence }, { accepted: [] }])('explains an unrecognised kind using the site evidence list $accepted', async ({ accepted }) => {
    render(engineFor(engine({
      'look:unsure': ok({ ...view, evidence: accepted }),
      '/v1/context/review': () => ({ status: 400, body: { error: 'refused', code: 'evidence_unknown', message: 'Unknown evidence' } }),
    }), <DecisionsScreen />).node);
    fireEvent.click(await screen.findByRole('button', { name: d.confirm(2) }));
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: en.model.confirm }));
    const link = await screen.findByRole('link', { name: en.confirmationEvidence.settings });
    expect(link.getAttribute('href')).toBe('#/settings?section=confirmation-evidence');
    const message = link.closest('p');
    expect(message?.textContent).toContain(accepted.length === 0 ? en.confirmationEvidence.empty : en.confirmationEvidence.accepted(accepted.map((kind) => kind.label)));
    expect(message?.textContent).toContain(en.confirmationEvidence.add);
  });
  it('groups names by machine with the reason once, one action per row, and one Confirm at the foot', async () => {
    const { node } = engineFor(engine(), <DecisionsScreen />);
    const { container } = render(node);
    const table = await screen.findByRole('table', { name: d.names });
    const press = within(table).getByRole('columnheader', { name: /press-1/ });
    expect(press.textContent).toContain('the name looks like a temperature');
    expect(within(table).getAllByText('the name looks like a temperature')).toHaveLength(1);
    // A group of one is one row: no head, its reason in plain words under its name.
    expect(within(table).queryByRole('columnheader', { name: /GAA5/ })).toBeNull();
    const lone = within(table).getByText('GAA5/pHValue').closest('tr');
    expect(lone?.textContent).toContain(d.notInPattern('GAA5', 'Area'));
    expect(lone?.textContent).toContain('GAA5 is not in the naming pattern yet: say what it is (an area?)');
    expect(within(table).queryByText(/No known pattern matched/)).toBeNull();
    // A group of two or more: its count and one action for all of them.
    expect(press.textContent).toContain(d.groupCount(2));
    expect(within(table).getByRole('button', { name: d.confirmGroup(2, 'press-1') })).toBeTruthy();
    // The group reads as one block: its own body, a gap row first, then its head, then its tags
    // inset under it; the group's Confirm stays on the head row, and a lone row is outside.
    const block = press.closest('tbody');
    expect(block?.classList.contains('decision-block')).toBe(true);
    expect(block?.firstElementChild?.classList.contains('decision-gap')).toBe(true);
    expect(block?.firstElementChild?.getAttribute('aria-hidden')).toBe('true');
    expect(press.closest('tr')?.classList.contains('decision-group')).toBe(true);
    const head = press.closest('tr');
    if (head === null || block === null) throw new Error('the group has no head row or block');
    expect(within(head).getByRole('button', { name: d.confirmGroup(2, 'press-1') })).toBeTruthy();
    expect(within(block).getByText('TT101_PV').closest('tbody')).toBe(block);
    expect(lone?.closest('tbody')?.classList.contains('decision-block')).toBe(false);
    // One header row, one header cell per column.
    const heads = table.querySelectorAll('thead tr');
    expect(heads).toHaveLength(1);
    expect(heads[0]?.querySelectorAll('th[scope="col"]')).toHaveLength(4);
    expect(within(table).getByRole('button', { name: d.changeOf('TT101_PV') }).textContent).toBe(d.change);
    expect(within(table).getByRole('button', { name: d.answerOf('GAA5/pHValue') }).textContent).toBe(d.answer);
    // No picker in the way of the list.
    expect(screen.queryByRole('combobox')).toBeNull();
    expect(screen.getByRole('button', { name: d.confirm(2) })).toBeTruthy();
    expect(container.querySelectorAll('[data-primary]')).toHaveLength(1);
    // Filters with counts; kinds Kyubi does not hold yet are not drawn.
    const filters = screen.getByRole('group', { name: d.filters });
    expect(within(filters).getByRole('button', { name: `${d.all}4` })).toBeTruthy();
    expect(within(filters).getByRole('button', { name: `${d.kinds.names}3` })).toBeTruthy();
    expect(within(filters).getByRole('button', { name: `${d.kinds.rules}1` })).toBeTruthy();
    for (const kind of [d.kinds.ontology, d.kinds.writes, d.kinds.learning]) {
      expect(within(filters).queryByRole('button', { name: new RegExp(`^${kind}`, 'u') })).toBeNull();
    }
    expectAccessible(container);
  });

  it('asks once how the names were checked, then confirms every proposed name with it', async () => {
    const { fake, node } = engineFor(engine(), <DecisionsScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: d.confirm(2) }));
    const dialog = screen.getByRole('dialog', { name: d.confirmTitle(2) });
    // Only the kinds a person can say here: a start on request is asked machine by machine.
    const select = within(dialog).getByLabelText(d.checked);
    expect(within(select).getAllByRole('option').map((o) => o.textContent)).toEqual(['Checked against the drawing', 'Two people agree']);
    fireEvent.change(select, { target: { value: 'two-people' } });
    fireEvent.click(within(dialog).getByRole('button', { name: en.model.confirm }));
    await waitFor(() => {
      expect(fake.calls.filter((c) => c.path === '/v1/context/review')).toHaveLength(2);
    });
    expect(fake.calls.filter((c) => c.path === '/v1/context/review').map((c) => c.body.edit)).toEqual([
      { edit: 'confirm', tag: { device: 'press-1', address: 'TT101_PV' }, evidence: 'two-people' },
      { edit: 'confirm', tag: { device: 'press-1', address: 'TT102_PV' }, evidence: 'two-people' },
    ]);
    expect(await screen.findByText(en.model.done)).toBeTruthy();
  });

  it('reports completed decisions and stops before sending another edit if the revision read fails', async () => {
    const { fake, node } = engineFor(engine({
      'look:unsure': (body: Record<string, unknown>) => body.limit === 1
        ? { status: 503, body: { error: 'unavailable' } }
        : { status: 200, body: view },
    }), <DecisionsScreen />);
    render(node);
    const confirm = await screen.findByRole('button', { name: d.confirm(2) });
    fireEvent.click(confirm);
    const dialog = screen.getByRole('dialog', { name: d.confirmTitle(2) });
    fireEvent.click(within(dialog).getByRole('button', { name: en.model.confirm }));
    expect(await screen.findByText(en.changePartial(1, 2))).toBeTruthy();
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(fake.calls.filter((call) => call.path === '/v1/context/apply')).toHaveLength(1);
  });

  it('answers a tag without a proposal in place, then asks before it is recorded', async () => {
    const { fake, node } = engineFor(engine(), <DecisionsScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: d.answerOf('GAA5/pHValue') }));
    fireEvent.change(screen.getByLabelText('Machine'), { target: { value: 'tank-1' } });
    fireEvent.click(screen.getByRole('button', { name: en.model.saveCorrection }));
    const dialog = screen.getByRole('dialog', { name: d.changeTitle('GAA5/pHValue') });
    fireEvent.click(within(dialog).getByRole('button', { name: en.model.confirm }));
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body.edit).toEqual({ edit: 'correct', tag: { device: 'press-1', address: 'GAA5/pHValue' }, cells: { equipment: 'tank-1' }, evidence: 'drawing' });
    });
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
    await screen.findByRole('table', { name: d.names });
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
    expect(within(filters).getByRole('button', { name: `${d.kinds.learning}1` })).toBeTruthy();
    // Three names, one rule change and one model version.
    await waitFor(() => { expect(within(filters).getByRole('button', { name: `${d.all}5` })).toBeTruthy(); });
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
