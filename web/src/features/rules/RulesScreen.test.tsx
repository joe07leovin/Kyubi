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
