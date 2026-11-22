import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import type { ReactNode } from 'react';
import { beforeEach, describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, settings, type Handler } from '../../test/fakeEngine';
import { NOW, upSource, plant, tag, unsure, machineMeasures, machines, sources } from '../../test/samples';
import { screenFor } from '../../app/registry';
import { ModelScreen } from './ModelScreen';

const m = en.model;
const calm = { 'look:sources': ok({ ...sources, sources: [upSource] }) };
const kinds = [{ id: 'requested-start', label: 'Started on request and seen', needs_shift: true }, { id: 'drawing', label: 'Matches a drawing', needs_shift: false }];
beforeEach(() => { window.location.hash = '#/model'; });
const reviewed = ok({ state: 'ready', value: { digest: 'd1', expires_at_ms: 1, approval_required: false } });
const applied = { '/v1/context/review': reviewed, '/v1/context/apply': ok({ id: 'change-1' }), '/v1/jobs/progress': ok({ state: 'complete', result: null }) };

function withEngine(routes: Record<string, Handler>, children: ReactNode) {
  return engineFor({ 'look:plant': ok(plant), 'look:machines': ok(machines), 'look:sources': ok(sources), 'look:measures': ok(machineMeasures), 'look:unknown_words': ok({ items: [], next: null }), ...routes }, children, {
    settings: { ...settings, refresh_ms: 60_000 },
  });
}

function confirmInDialog() {
  const dialog = screen.getByRole('dialog');
  fireEvent.click(within(dialog).getByRole('button', { name: m.confirm }));
}

describe('ModelScreen', () => {
  it('shows each unsure tag with guess, confidence and reason, and the plant tree', async () => {
    const { node } = withEngine({ 'look:unsure': ok(unsure([tag('TT101_PV')])) }, <ModelScreen />);
    const { container } = render(node);
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    expect(await screen.findByText('TT101_PV')).toBeTruthy();
    expect(screen.getByText('Medium')).toBeTruthy();
    expect(screen.getByText('name contains a known machine word')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: m.tabs.plant }));
    expect(await screen.findByText(en.r3.machines(1, 1))).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    expect(await screen.findByText(m.wordsEmpty)).toBeTruthy();
    expectAccessible(container);
  });

  it('asks for the plant top level once, not once for the summary and again for the tree', async () => {
    const { node, fake } = withEngine({ 'look:unsure': ok(unsure([])) }, <ModelScreen />);
    render(node);
    await screen.findByText(en.r3.machines(1, 1));
    const tops = fake.calls.filter((c) => c.body.operation === 'machines');
    expect(tops).toHaveLength(1);
  });

  it('confirms a tag only after asking, through review and apply on the same view, then says so', async () => {
    const { fake, node } = withEngine({ 'look:unsure': ok(unsure([tag('TT101_PV')])), ...applied }, <ModelScreen />);
    render(node);
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    fireEvent.click(await screen.findByRole('button', { name: m.confirm }));
    expect(fake.calls.some((c) => c.path === '/v1/context/review')).toBe(false);
    expect(screen.getByRole('dialog', { name: m.sureTitle('TT101_PV') })).toBeTruthy();
    confirmInDialog();
    const done = await screen.findByRole('status', { name: m.done });
    await waitFor(() => {
      expect(document.activeElement).toBe(done.parentElement);
    });
    const review = fake.calls.find((c) => c.path === '/v1/context/review');
    expect(review?.body).toMatchObject({ candidate: { digest: 'view-1' }, edit: { edit: 'confirm' } });
  });

  it('on a stale view shows the reason and loads the list again', async () => {
    let view = 'view-1';
    const { fake, node } = withEngine(
      {
        'look:unsure': () => ({ status: 200, body: { ...unsure([tag('TT101_PV')]), view } }),
        '/v1/context/review': () => {
          view = 'view-2';
          return { status: 409, body: { error: 'conflict', message: 'conflict' } };
        },
      },
      <ModelScreen />,
    );
    render(node);
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    fireEvent.click(await screen.findByRole('button', { name: m.confirm }));
    confirmInDialog();
    expect(await screen.findByRole('alert', { name: en.refused.conflict })).toBeTruthy();
    const asked = 1;
    await waitFor(() => {
      expect(fake.calls.filter((c) => c.body.operation === 'unsure').length).toBeGreaterThan(asked);
    });
    fireEvent.click(screen.getByRole('button', { name: m.confirm }));
    confirmInDialog();
    await waitFor(() => {
      expect(fake.calls.filter((c) => c.path === '/v1/context/review').at(-1)?.body).toMatchObject({ candidate: { digest: 'view-2' } });
    });
  });

  it('offers only Correct for a tag the check would refuse, and sends the correction', async () => {
    const { fake, node } = withEngine({ 'look:unsure': ok(unsure([tag('TT9', { problems: ['`area`: required value is empty'], look_alikes: 3 })])), ...applied }, <ModelScreen />);
    render(node);
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    const row = await screen.findByRole('row', { name: /TT9/ });
    expect(within(row).queryByRole('button', { name: m.confirm })).toBeNull();
    fireEvent.click(within(row).getByRole('button', { name: m.correct }));
    expect(screen.queryByRole('button', { name: m.confirmAlike(3) })).toBeNull();
    expect(screen.getByText('`area`: required value is empty')).toBeTruthy();
    const field = screen.getByLabelText('Machine');
    expect(document.activeElement).toBe(field);
    fireEvent.change(field, { target: { value: 'Press 2' } });
    fireEvent.click(screen.getByRole('button', { name: m.saveCorrection }));
    confirmInDialog();
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body).toMatchObject({
        edit: { edit: 'correct', cells: { equipment: 'Press 2' } },
      });
    });
  });

  it('confirms look-alikes together in one change', async () => {
    const { fake, node } = withEngine({ 'look:unsure': ok(unsure([tag('TT101_PV', { look_alikes: 4 })])), ...applied }, <ModelScreen />);
    render(node);
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    fireEvent.click(await screen.findByRole('button', { name: m.correct }));
    fireEvent.click(screen.getByRole('button', { name: m.confirmAlike(4) }));
    expect(screen.getByRole('dialog', { name: m.sureAlike('TT101_PV', 4) })).toBeTruthy();
    confirmInDialog();
    await waitFor(() => {
      expect(fake.calls.filter((c) => c.path === '/v1/context/review')).toHaveLength(1);
    });
    expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body).toMatchObject({ edit: { edit: 'confirm_look_alikes' } });
  });

  it('says when every tag is sure', async () => {
    const { node } = withEngine({ 'look:unsure': ok(unsure([])) }, <ModelScreen />);
    render(node);
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    expect(await screen.findByText(m.unsureEmpty)).toBeTruthy();
  });

  it('shows schema-owned machines under place headings, never signal leaves', async () => {
    const { node } = withEngine({ 'look:unsure': ok(unsure([])) }, <ModelScreen />);
    render(node);
    expect(await screen.findByText('Packaging hall')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: m.select('Press 1') }));
    expect(await screen.findByText('oil temperature')).toBeTruthy();
    expect(screen.queryByRole('button', { name: m.select('oil temperature') })).toBeNull();
    expect(screen.getByText('press must have temperature')).toBeTruthy();
    expect(screen.getByText(en.r3.typeFrom('press', 'Packaging hall', 'company-schema'))).toBeTruthy();
  });
  it('shows one row per tag with its name, proposal, reason and confidence, grouped by machine', async () => {
    const tags = [tag('TT1', { machine: 'press-1', proposed: 'Press 1 oil temperature', questions: ['Is this one in degF?'] }), tag('TT2', { machine: 'press-1', confidence: 'High' }), tag('FT9', { machine: '' })];
    const { node } = withEngine({ 'look:unsure': ok(unsure(tags)), ...calm }, <ModelScreen />);
    const { container } = render(node);
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    const row = await screen.findByRole('row', { name: /TT1/ });
    for (const text of ['TT1', 'Press 1 oil temperature', 'name contains a known machine word', 'Is this one in degF?', 'Medium']) { expect(within(row).getByText(text)).toBeTruthy(); }
    for (const name of [m.confirm, m.correct, m.reject]) { expect(within(row).getByRole('button', { name })).toBeTruthy(); }
    expect(within(screen.getByRole('row', { name: /TT2/ })).getByText('Machine: Press 1')).toBeTruthy();
    expect(within(screen.getByRole('row', { name: /FT9/ })).getByText('Medium')).toBeTruthy();
    const body = screen.getAllByRole('row').filter((r) => within(r).queryAllByRole('columnheader').length === 0);
    expect(body).toHaveLength(tags.length + 2);
    expect(screen.getByRole('rowheader', { name: new RegExp(`^press-1.*${m.tagCount(2)}`) })).toBeTruthy();
    expect(screen.getByRole('rowheader', { name: new RegExp(`^${m.noMachine}`) })).toBeTruthy();
    expect(container.querySelectorAll('article')).toHaveLength(0);
    expect(container.querySelectorAll('.btn')).toHaveLength(1);
    expect(container.textContent).not.toContain('%');
    expectAccessible(container);
  });

  it('says why a tag has no proposal and what a person could do, and offers no Confirm for it', async () => {
    const unknown = tag('LIC100', { state: 'unknown', unknown: 'stopped', guess: [], confidence: 'Low', reason: 'it has not changed since reading began', ask: 'Start it and Kyubi will watch.' });
    const { node } = withEngine({ 'look:unsure': ok(unsure([unknown])) }, <ModelScreen />);
    render(node);
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    const row = await screen.findByRole('row', { name: /LIC100/ });
    for (const text of [m.noProposal, 'it has not changed since reading began', 'Start it and Kyubi will watch.', m.unknownWhy.stopped ?? '']) { expect(within(row).getByText(text)).toBeTruthy(); }
    expect(within(row).queryByRole('button', { name: m.confirm })).toBeNull();
    expect(within(row).queryByRole('button', { name: m.reject })).toBeNull();
    expect(within(row).getByRole('button', { name: m.correct })).toBeTruthy();
  });

  it('keeps Confirm off until a way of checking is chosen, then sends it', async () => {
    const { fake, node } = withEngine({ 'look:unsure': ok(unsure([tag('TT1')], { evidence: kinds })), ...applied }, <ModelScreen />);
    render(node);
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    const confirm = await screen.findByRole('button', { name: m.confirm });
    expect(confirm.hasAttribute('disabled')).toBe(true);
    expect(screen.getByText(m.evidenceNeeded).id).toBe(confirm.getAttribute('aria-describedby'));
    fireEvent.change(screen.getByLabelText(m.evidence), { target: { value: 'drawing' } });
    expect(window.location.hash).toContain('evidence=drawing');
    expect(screen.queryByText(m.evidenceNeeded)).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: m.confirm }));
    confirmInDialog();
    await waitFor(() => { expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body.edit).toEqual({ edit: 'confirm', tag: tag('TT1').tag, evidence: 'drawing' }); });
  });

  it('sends no evidence when the view lists none', async () => {
    const { fake, node } = withEngine({ 'look:unsure': ok(unsure([tag('TT1')])), ...applied }, <ModelScreen />);
    render(node);
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    expect(screen.queryByLabelText(m.evidence)).toBeNull();
    fireEvent.click(await screen.findByRole('button', { name: m.confirm }));
    confirmInDialog();
    await waitFor(() => { expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body.edit).toEqual({ edit: 'confirm', tag: tag('TT1').tag }); });
  });

  it('confirms every sure name of a machine in one change, and says how many', async () => {
    const tags = [tag('TT1', { machine: 'press-1', confidence: 'High' }), tag('TT2', { machine: 'press-1', confidence: 'High' }), tag('TT3', { machine: 'press-1' }), tag('TT4', { machine: 'press-2' })];
    window.location.hash = '#/model?evidence=drawing';
    const { fake, node } = withEngine({ 'look:unsure': ok(unsure(tags, { evidence: kinds })), ...applied, ...calm }, <ModelScreen />);
    const { container } = render(node);
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    const all = await screen.findByRole('button', { name: m.confirmSure('press-1') });
    expect(screen.queryByRole('button', { name: m.confirmSure('press-2') })).toBeNull();
    expect(all.className).toBe('btn');
    expect(container.querySelectorAll('.btn')).toHaveLength(1);
    fireEvent.click(all);
    const dialog = screen.getByRole('dialog', { name: m.sureAllTitle('press-1') });
    expect(within(dialog).getByText(m.sureAllBody(2, false))).toBeTruthy();
    expect(m.sureAllBody(2, false)).toContain('2 sure names');
    confirmInDialog();
    await waitFor(() => { expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body.edit).toEqual({ edit: 'confirm_sure', machine: 'press-1', evidence: 'drawing' }); });
  });

  it('rejects a proposal only with a reason', async () => {
    const { fake, node } = withEngine({ 'look:unsure': ok(unsure([tag('TT1')])), ...applied }, <ModelScreen />);
    render(node);
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    fireEvent.click(await screen.findByRole('button', { name: m.reject }));
    const form = screen.getByRole('form', { name: m.rejecting('TT1') });
    const send = within(form).getByRole('button', { name: m.reject });
    expect(send.hasAttribute('disabled')).toBe(true);
    fireEvent.change(within(form).getByLabelText(m.rejectReason), { target: { value: '   ' } });
    fireEvent.submit(form);
    expect(screen.queryByRole('dialog')).toBeNull();
    fireEvent.change(within(form).getByLabelText(m.rejectReason), { target: { value: ' not on this machine ' } });
    fireEvent.click(send);
    expect(screen.getByRole('dialog', { name: m.rejectTitle('TT1') })).toBeTruthy();
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: m.confirm }));
    await waitFor(() => { expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body.edit).toEqual({ edit: 'reject', tag: tag('TT1').tag, reason: 'not on this machine' }); });
  });

  it('watches a machine a person starts, shows what moved, and confirms with the time asked', async () => {
    const tags = [tag('TT1', { machine: 'press-1', shifted_at_ms: NOW + 1_000 }), tag('TT2', { machine: 'press-1', shifted_at_ms: NOW - 1_000 }), tag('LIC1', { machine: 'press-1', state: 'unknown', unknown: 'stopped', ask: 'Start it and Kyubi will watch.' })];
    const { fake, node } = withEngine({ 'look:unsure': ok(unsure(tags, { evidence: kinds })), ...applied }, <ModelScreen />);
    render(node);
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    fireEvent.change(await screen.findByLabelText(m.evidence), { target: { value: 'requested-start' } });
    const moved = () => within(screen.getByRole('row', { name: /TT1/ }));
    expect(moved().getByRole('button', { name: m.confirm }).hasAttribute('disabled')).toBe(true);
    expect(screen.queryByText(m.notMoved)).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: m.starting('press-1') }));
    expect(screen.getByRole('status').textContent).toBe(m.watching('press-1', NOW));
    expect(m.watching('press-1', NOW)).toMatch(/^Watching press-1 since \d\d:\d\d:\d\d\. Kyubi only watches; it does not start anything\.$/);
    expect(moved().getByText(m.movedAt(NOW + 1_000))).toBeTruthy();
    expect(m.movedAt(NOW + 1_000)).toMatch(/^Moved at \d\d:\d\d:\d\d$/);
    const still = within(screen.getByRole('row', { name: /TT2/ }));
    expect(still.getByText(m.notMoved)).toBeTruthy();
    expect(still.getByRole('button', { name: m.confirm }).hasAttribute('disabled')).toBe(true);
    expect(fake.calls.some((c) => c.path !== '/v1/look')).toBe(false);
    fireEvent.click(moved().getByRole('button', { name: m.confirm }));
    confirmInDialog();
    await waitFor(() => { expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body.edit).toEqual({ edit: 'confirm', tag: tag('TT1').tag, evidence: 'requested-start', asked_at_ms: NOW }); });
    fireEvent.click(await screen.findByRole('button', { name: m.stopWatchingOf('press-1') }));
    expect(screen.queryByText(m.notMoved)).toBeNull();
    expect(window.location.hash).not.toContain('watch=');
  });

  it('shows hostile names, reasons and machines as plain text', async () => {
    const script = '<img src=x onerror=alert(1)>';
    const sql = "'; DROP TABLE tags; --";
    const tags = [tag(script, { machine: script, proposed: sql, reason: script, ask: sql, questions: [script + sql], confidence: 'High' })];
    const { node } = withEngine({ 'look:unsure': ok(unsure(tags)) }, <ModelScreen />);
    const { container } = render(node);
    fireEvent.click(screen.getByRole('button', { name: /^Names/ }));
    expect((await screen.findAllByText(script)).length).toBeGreaterThan(1);
    expect(screen.getAllByText(sql).length).toBeGreaterThan(1);
    expect(screen.getByRole('button', { name: m.confirmSure(script) })).toBeTruthy();
    expect(container.querySelector('img')).toBeNull();
  });

  it('keeps tag names in a Model tab with the count to confirm: the groups first, then the table', async () => {
    window.location.hash = '#/model?tab=naming';
    const { node } = withEngine({ 'look:unsure': ok(unsure([tag('TT1')])), 'look:name_groups': ok({ view: 'view-1', sure_at_percent: 80, sure: { key: 'sure', by: 'sure', label: '', proposed: '', count: 0, preview: [], digest: 'd' }, likely: [], likely_not_shown: 0, unknown: [], unknown_total: 0 }), ...calm }, <ModelScreen />);
    const { container } = render(node);
    expect(await screen.findByRole('button', { name: m.namingTab(1) })).toBeTruthy();
    expect(await screen.findByText(m.groups.none)).toBeTruthy();
    expect(await screen.findByRole('row', { name: /TT1/ })).toBeTruthy();
    expect(screenFor('#/setup/tag-names').Screen).not.toBe(screenFor('#/model').Screen);
    expectAccessible(container);
  });

  it('keeps Plant, Ontology and drawing regions, and shows no invented binding', async () => {
    const child = { ...plant, page: { next: null, items: [{ measures: 1, id: 'm1', level: null, label: 'oil temperature', class: null, children: 0 }] } };
    const { node } = withEngine({ 'look:unsure': ok(unsure([])), 'look:plant': (body) => ({ status: 200, body: body.parent === null ? plant : child }) }, <ModelScreen />);
    render(node);
    expect(screen.getByRole('button', { name: m.tabs.plant }).getAttribute('aria-pressed')).toBe('true');
    fireEvent.click(await screen.findByRole('button', { name: m.select('Press 1') }));
    expect(await screen.findByText('oil temperature')).toBeTruthy();
    expect(screen.getByText('D:100')).toBeTruthy();
    expect(screen.getByText('41')).toBeTruthy();
    expect(screen.getByText(en.age.ago(4000))).toBeTruthy();
    for (const name of [m.relations, m.context]) { expect(within(screen.getByRole('region', { name })).getByText(en.unavailable)).toBeTruthy(); }
    for (const name of [m.tabs.ontology, m.tabs.drawings]) {
      fireEvent.click(screen.getByRole('button', { name }));
      expect(within(screen.getByRole('region', { name })).getByText(en.unavailable)).toBeTruthy();
    }
  });

});
