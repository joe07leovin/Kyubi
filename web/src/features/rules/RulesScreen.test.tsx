import userEvent from '@testing-library/user-event';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { RuleView } from '../../api/types';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, refuse } from '../../test/fakeEngine';
import { AT, ruleDetail, ruleList } from '../../test/samples';
import { RulesScreen } from './RulesScreen';

const t = en.rules;
const reviewed = ok({ state: 'ready', value: { digest: 'cd'.repeat(32), expires_at_ms: AT, approval_required: false } });
const engine = (rule: RuleView = ruleDetail, extra = {}) => ({
  'look:rules': ok(ruleList),
  'look:rule': ok(rule),
  '/v1/rules/review': reviewed,
  '/v1/rules/apply': ok({ id: 'change-1' }),
  '/v1/jobs/progress': ok({ state: 'complete', result: null }),
  ...extra,
});

afterEach(() => {
  window.location.hash = '';
});

describe('Rules', () => {
  it('lists the rules with their state and shows the picked one as asked, then When, Only if and Do', async () => {
    const { node } = engineFor(engine(), <RulesScreen />);
    const { container } = render(node);
    expect(await screen.findByRole('heading', { level: 2, name: 'Oil hot while the press is busy' })).toBeTruthy();
    const list = screen.getByRole('list', { name: t.list });
    expect(within(list).getAllByRole('button')).toHaveLength(3);
    expect(screen.getByText(ruleDetail.asked?.sentence ?? '')).toBeTruthy();
    expect(screen.getByRole('region', { name: t.when }).textContent).toContain('64 °C · 6 min');
    expect(screen.getByRole('region', { name: t.onlyIf }).textContent).toContain('none open');
    expect(screen.getByRole('region', { name: t.then }).textContent).toContain('#4182 · 17:00');
    // Filters with counts; a filter with nothing in it is left out.
    const filters = screen.getByRole('group', { name: t.filters });
    expect(within(filters).getByRole('button', { name: `${t.firing}1` })).toBeTruthy();
    expect(within(filters).getByRole('button', { name: `${t.crossSite}1` })).toBeTruthy();
    expect(screen.getByRole('switch', { name: t.runs('Oil hot while the press is busy') }).getAttribute('aria-checked')).toBe('true');
    expect(container.querySelectorAll('[data-primary]')).toHaveLength(1);
    expectAccessible(container);
  });

  it('pauses a rule through a reviewed change', async () => {
    const { fake, node } = engineFor(engine(), <RulesScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('switch', { name: t.runs('Oil hot while the press is busy') }));
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/rules/review')?.body).toEqual({ resource: 'rule', candidate: { id: 'oil-hot-press-busy', digest: 'rule-oil-3' }, change: { change: 'pause' } });
    });
    expect(await screen.findByText(t.done)).toBeTruthy();
  });

  it('shows a proposed change beside the running version and sends it for approval', async () => {
    window.location.hash = '#/rules?rule=oil-hot-press-busy&tab=change';
    const { fake, node } = engineFor(engine(), <RulesScreen />);
    render(node);
    const now = await screen.findByRole('region', { name: t.nowVersion(3) });
    const next = screen.getByRole('region', { name: t.proposedVersion(4) });
    expect(within(now).getAllByRole('listitem')).toHaveLength(2);
    expect(within(next).getByText(t.was('press-1'))).toBeTruthy();
    expect(next.querySelector('[data-change="added"]')?.textContent).toContain('Only on weekdays');
    expect(screen.getByText(t.keepsRunning(3, 4))).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: t.send }));
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/rules/review')?.body.change).toEqual({ change: 'send', version: 4 });
    });
  });

  it('shows the versions with Git and the rule as a file, and offers it to the sites it fits', async () => {
    window.location.hash = '#/rules?rule=oil-hot-press-busy&tab=history';
    const { fake, node } = engineFor(engine(), <RulesScreen />);
    render(node);
    expect(await screen.findByText(t.gitSync('plant-rules', 'main'))).toBeTruthy();
    expect(screen.getByText(t.commit('4e1a9c2'))).toBeTruthy();
    expect(screen.getByText(/rule: oil-hot-press-busy/)).toBeTruthy();
    fireEvent.click(within(screen.getByRole('group', { name: t.sections })).getByRole('button', { name: t.tabs.sites }));
    // Only a site the rule fits can be offered.
    expect(screen.getByRole('checkbox', { name: t.pickSite('Second plant') })).toBeTruthy();
    expect(screen.queryByRole('checkbox', { name: t.pickSite('Third plant') })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: t.offer(1) }));
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/rules/review')?.body.change).toEqual({ change: 'offer', sites: ['Second plant'] });
    });
  });

  it('compares two versions in plain words, with both replayed on the same readings and the exact lines folded', async () => {
    window.location.hash = '#/rules?rule=oil-hot-press-busy&tab=history';
    const compare = ok({
      id: 'oil-hot-press-busy', from: 2, to: 3,
      changes: [{ change: 'changed', text: 'above 60 °C for 2 min', detail: null, was: 'above 60 °C' }, { change: 'added', text: 'notify the shift lead after 10 min', detail: null, was: null }],
      lines: [{ change: 'same', text: 'rule: oil-hot-press-busy' }, { change: 'removed', text: 'version: 2' }, { change: 'added', text: 'version: 3' }],
      fired: { days: 7, from: [AT - 86_400_000, AT - 2 * 86_400_000], to: [AT - 86_400_000] },
    });
    const { fake, node } = engineFor(engine({ ...ruleDetail, proposed: null }, { 'look:rule_compare': compare }), <RulesScreen />);
    const { container } = render(node);
    // Each version says why it was made; the one before the running one is picked.
    expect(await screen.findByText('Not while a work order is open')).toBeTruthy();
    expect(screen.getByRole('button', { name: t.pickVersion(2) }).getAttribute('aria-pressed')).toBe('true');
    expect(screen.getByRole('button', { name: t.goBack(2) })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: t.compare(2, 3) }));
    const compared = await screen.findByRole('region', { name: t.compared(2, 3) });
    await within(compared).findByText(t.meansText(7, 2, 2, 3, 1));
    expect(fake.calls.find((c) => c.body.operation === 'rule_compare')?.body).toEqual({ operation: 'rule_compare', id: 'oil-hot-press-busy', from: 2, to: 3 });
    expect(within(compared).getByText('above 60 °C').className).toBe('was');
    expect(within(compared).getByText(t.added('notify the shift lead after 10 min'))).toBeTruthy();
    // The exact lines are folded until asked for.
    const lines = compared.querySelector('details');
    expect(lines?.open).toBe(false);
    expect(within(compared).getByText(t.exactLines(2))).toBeTruthy();
    // The file comes back in its place.
    fireEvent.click(within(compared).getByRole('button', { name: t.showFile }));
    expect(await screen.findByText(/version: 3/)).toBeTruthy();
    expect(container.querySelectorAll('[data-primary]')).toHaveLength(1);
    expectAccessible(container);
  });

  it('goes back to an older version only with a why, as a new version that waits for approval', async () => {
    window.location.hash = '#/rules?rule=oil-hot-press-busy&tab=history';
    const { fake, node } = engineFor(engine({ ...ruleDetail, proposed: null }), <RulesScreen />);
    const { container } = render(node);
    fireEvent.click(await screen.findByRole('button', { name: t.goBack(2) }));
    // The form's Send is the one primary while it is open.
    const send = screen.getByRole('button', { name: t.send });
    expect(send.hasAttribute('disabled')).toBe(true);
    expect(container.querySelectorAll('[data-primary]')).toHaveLength(1);
    expect(screen.getByText(t.goBackWaits(2, 4, 3))).toBeTruthy();
    await userEvent.type(screen.getByLabelText(t.why), 'Notifying after 10 min woke the shift lead for nothing');
    fireEvent.click(send);
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/rules/review')?.body.change).toEqual({ change: 'restore', version: 2, why: 'Notifying after 10 min woke the shift lead for nothing' });
    });
  });

  it('compares any two versions picked, and offers no going back while a version waits', async () => {
    window.location.hash = '#/rules?rule=oil-hot-press-busy&tab=history&versions=3,2';
    render(engineFor(engine(), <RulesScreen />).node);
    expect(await screen.findByRole('button', { name: t.compare(2, 3) })).toBeTruthy();
    expect(screen.queryByRole('button', { name: t.goBack(2) })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: t.pickVersion(3) }));
    // One left (the older): compared with the running one; no going back while v4 waits.
    expect(screen.getByRole('button', { name: t.compare(2, 3) })).toBeTruthy();
    expect(screen.queryByRole('button', { name: t.goBack(2) })).toBeNull();
  });

  it('shows a draft by Ask with what it would have done, and Discard or Send for approval', async () => {
    const draft: RuleView = { ...ruleDetail, rule: { ...ruleDetail.rule, state: 'draft', name: 'Press hot while idle' }, proposed: null, versions: [], file: null, sites: [], would_have_fired: { days: 30, at_ms: [AT - 86_400_000, AT - 2 * 86_400_000] } };
    render(engineFor(engine(draft), <RulesScreen />).node);
    expect(await screen.findByText(t.draftHead)).toBeTruthy();
    expect(screen.getByText(new RegExp(`^${t.wouldHave(30, 2, '').split(' · ')[0] ?? ''}`))).toBeTruthy();
    expect(screen.getByRole('button', { name: t.discard })).toBeTruthy();
    expect(screen.getByRole('button', { name: t.send })).toBeTruthy();
    expect(screen.queryByRole('switch')).toBeNull();
  });

  it('says Kyubi does not run rules yet when no card has a value now', async () => {
    const idle = (cards: RuleView['when']) => cards.map((c) => ({ ...c, now: null, state: 'idle' as const }));
    const quiet: RuleView = { ...ruleDetail, rule: { ...ruleDetail.rule, state: 'running' }, when: idle(ruleDetail.when), only_if: idle(ruleDetail.only_if), then: idle(ruleDetail.then) };
    render(engineFor(engine(quiet), <RulesScreen />).node);
    expect(await screen.findByText(t.notRunYet)).toBeTruthy();
  });

  it('leads with the rule list; the new-rule box opens from New rule and closes again', async () => {
    render(engineFor(engine(ruleDetail), <RulesScreen />).node);
    expect(await screen.findByRole('list', { name: t.list })).toBeTruthy();
    expect(screen.queryByRole('region', { name: en.checking.editor })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: en.checking.newRule }));
    expect(await screen.findByRole('region', { name: en.checking.editor })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: en.checking.closeEditor }));
    expect(screen.queryByRole('region', { name: en.checking.editor })).toBeNull();
  });

  it('where rules are not kept, never a dead line; the new-rule box opens empty only from New rule', async () => {
    render(engineFor(engine(ruleDetail, { 'look:rules': refuse(400, 'unsupported') }), <RulesScreen />).node);
    const open = await screen.findByRole('button', { name: en.checking.newRule });
    expect(screen.queryByRole('region', { name: en.checking.editor })).toBeNull();
    expect(screen.queryByText(en.refused.unsupported)).toBeNull();
    await userEvent.click(open);
    expect(await screen.findByRole('region', { name: en.checking.editor })).toBeTruthy();
    const box = screen.getByLabelText<HTMLTextAreaElement>(en.checking.ruleLabel);
    expect(box.value).toBe('');
    expect(box.getAttribute('placeholder') ?? '').toBe('');
    expect(screen.getByRole('button', { name: en.checking.save }).hasAttribute('disabled')).toBe(true);
  });
});
