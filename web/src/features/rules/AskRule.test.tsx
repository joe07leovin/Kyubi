import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import type { AskDraftView } from '../../api/types';
import { App } from '../../app/App';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { fakeEngine, ok, refuse, settings, type Handler } from '../../test/fakeEngine';
import { NOW, ruleDetail, ruleList } from '../../test/samples';

const t = en.rules;
const SENTENCE = 'For each pump, flag seal temperature above 80 degrees Celsius';

const drafting = (extra: Partial<AskDraftView> = {}): AskDraftView => ({
  sentence: SENTENCE, state: 'drafting', for_each: null, when: null, only_if: null, then: null,
  assumptions: [], id: null, provider: null, elapsed_ms: 800, problem: null, ...extra,
});

async function onRules(routes: Record<string, Handler>) {
  window.location.hash = '#/rules';
  const fake = fakeEngine({ 'look:screens': ok(settings), 'look:rules': ok(ruleList), 'look:rule': ok(ruleDetail), ...routes });
  const view = render(<App fetcher={fake.fetcher} now={() => NOW} />);
  fireEvent.change(await screen.findByLabelText(en.login.token), { target: { value: 'good-token' } });
  fireEvent.click(screen.getByRole('button', { name: en.login.submit }));
  await screen.findByRole('navigation', { name: en.nav.label });
  fireEvent.click(screen.getByRole('button', { name: en.ask }));
  return { fake, ...view };
}

beforeEach(() => {
  window.sessionStorage.clear();
  window.localStorage.clear();
});

describe('Ask for a rule', () => {
  it('shows the cards as the answer streams in, then what to confirm, and sends it for approval only', async () => {
    // The engine's answers to the draft, in order: two while writing, then checked.
    const answers = [
      drafting({ for_each: 'every pump' }),
      drafting({ for_each: 'every pump', when: 'temperature > 80', elapsed_ms: 1600 }),
      drafting({ state: 'ready', for_each: 'every pump', when: 'temperature is above 80', then: 'Raise the flag "high seal temperature"', assumptions: ['Owner: operator', 'Exactly 80 °C does not flag'], id: 'hot-seal', provider: 'claude-sonnet', elapsed_ms: 4300 }),
    ];
    const ready = answers[2];
    let kept = false;
    const { fake, container } = await onRules({
      '/v1/ask/start': (body) => (body.sentence === SENTENCE ? { status: 200, body: { id: 'ask-1' } } : { status: 400, body: { error: 'invalid_request', message: '' } }),
      '/v1/ask/draft': () => ({ status: 200, body: kept ? { ...ready, state: 'kept' } : (answers.length > 1 ? answers.shift() : answers[0]) }),
      '/v1/ask/keep': () => { kept = true; return { status: 200, body: { ...drafting(), state: 'kept' } }; },
    });
    const panel = screen.getByRole('complementary', { name: en.ask });
    fireEvent.change(within(panel).getByLabelText(t.ask.label), { target: { value: SENTENCE } });
    fireEvent.click(within(panel).getByRole('button', { name: t.ask.start }));
    const review = await screen.findByRole('region', { name: t.ask.draftOf });
    // The asked sentence on top; the first card before the answer is whole.
    expect(within(review).getByText(SENTENCE)).toBeTruthy();
    expect(await within(review).findByText('every pump')).toBeTruthy();
    expect(within(review).getByRole('button', { name: t.send })).toHaveProperty('disabled', true);
    // Checked: every card, and what to confirm in the Ask panel.
    expect(await within(review).findByText('Raise the flag "high seal temperature"', {}, { timeout: 3000 })).toBeTruthy();
    expect(within(review).getByText('temperature is above 80')).toBeTruthy();
    expect(within(review).queryByRole('region', { name: t.onlyIf })).toBeNull();
    expect(within(panel).getByText(t.ask.left)).toBeTruthy();
    expect(within(panel).getByText('Owner: operator')).toBeTruthy();
    expectAccessible(container);
    const send = within(review).getByRole('button', { name: t.send });
    expect(send).toHaveProperty('disabled', false);
    fireEvent.click(send);
    await waitFor(() => { expect(kept).toBe(true); });
    expect(await within(panel).findByText(t.ask.kept)).toBeTruthy();
    expect(fake.calls.filter((c) => c.path === '/v1/ask/keep')).toHaveLength(1);
    expect(window.location.hash).toContain('ask=ask-1');
  });

  it('says why when no draft passes the check, and nothing can be sent', async () => {
    await onRules({
      '/v1/ask/start': ok({ id: 'ask-2' }),
      '/v1/ask/draft': ok(drafting({ state: 'failed', sentence: 'Flag the conveyor', problem: 'Use a kind from the site context.' })),
    });
    const panel = screen.getByRole('complementary', { name: en.ask });
    fireEvent.change(within(panel).getByLabelText(t.ask.label), { target: { value: 'Flag the conveyor' } });
    fireEvent.click(within(panel).getByRole('button', { name: t.ask.start }));
    expect(await within(panel).findByText(/Use a kind from the site context/)).toBeTruthy();
    const review = await screen.findByRole('region', { name: t.ask.draftOf });
    expect(within(review).getByRole('button', { name: t.send })).toHaveProperty('disabled', true);
    // Discard leaves the draft and shows the rules again.
    act(() => { fireEvent.click(within(review).getByRole('button', { name: t.discard })); });
    await waitFor(() => { expect(screen.queryByRole('region', { name: t.ask.draftOf })).toBeNull(); });
  });

  it('a box without Ask refuses the sentence plainly', async () => {
    await onRules({ '/v1/ask/start': refuse(501, 'unsupported') });
    const panel = screen.getByRole('complementary', { name: en.ask });
    fireEvent.change(within(panel).getByLabelText(t.ask.label), { target: { value: SENTENCE } });
    fireEvent.click(within(panel).getByRole('button', { name: t.ask.start }));
    expect(await within(panel).findByRole('alert')).toHaveProperty('textContent', t.ask.failed);
  });

  it('other screens ask the data instead, and say when this box cannot', async () => {
    window.location.hash = '#/';
    const fake = fakeEngine({ 'look:screens': ok(settings) });
    render(<App fetcher={fake.fetcher} now={() => NOW} />);
    fireEvent.change(await screen.findByLabelText(en.login.token), { target: { value: 'good-token' } });
    fireEvent.click(screen.getByRole('button', { name: en.login.submit }));
    await screen.findByRole('navigation', { name: en.nav.label });
    fireEvent.click(screen.getByRole('button', { name: en.ask }));
    const panel = screen.getByRole('complementary', { name: en.ask });
    expect(within(panel).queryByLabelText(t.ask.label)).toBeNull();
    expect(await within(panel).findByText(en.data.unavailable)).toBeTruthy();
  });
});
