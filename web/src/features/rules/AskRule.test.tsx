import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import type { AskDraftView } from '../../api/types';
import { App } from '../../app/App';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { fakeEngine, ok, refuse, settings, type Handler } from '../../test/fakeEngine';
import { askClaude, askOff, NOW, ruleDetail, ruleList } from '../../test/samples';

const t = en.rules;
const SENTENCE = 'For each pump, flag seal temperature above 80 degrees Celsius';

const drafting = (extra: Partial<AskDraftView> = {}): AskDraftView => ({
  sentence: SENTENCE, state: 'drafting', for_each: null, when: null, only_if: null, then: null,
  assumptions: [], id: null, provider: null, elapsed_ms: 800, problem: null, ...extra,
});

async function onRules(routes: Record<string, Handler>) {
  window.location.hash = '#/rules';
  const fake = fakeEngine({ 'look:screens': ok(settings), 'look:rules': ok(ruleList), 'look:rule': ok(ruleDetail), 'look:ask_setup': ok(askClaude), ...routes });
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
  it('checks names as the rule is typed and does not send it while a name is red', async () => {
    const red = { grammar: 'names-in-text', tokens: [], suggestions: [], not_shown: 0, diagnostics: [{ severity: 'error', start: 5, end: 11, message: 'not in this site; did you mean PT-101?', did_you_mean: ['PT-101'], fix: 'PT-101' }] };
    const { fake } = await onRules({ 'look:syntax_check': (body) => ({ status: 200, body: String(body.text).includes('PT-10l') ? red : { ...red, diagnostics: [] } }) });
    const panel = screen.getByRole('complementary', { name: en.ask });
    fireEvent.change(await within(panel).findByLabelText(t.ask.label), { target: { value: 'When PT-10l is above 6' } });
    expect(await within(panel).findByText(en.checking.toFix(1))).toBeTruthy();
    expect(within(panel).getByRole('button', { name: t.ask.start })).toHaveProperty('disabled', true);
    fireEvent.click(within(panel).getByRole('button', { name: en.checking.use('PT-101') }));
    expect(await within(panel).findByText(en.checking.ready)).toBeTruthy();
    expect(within(panel).getByRole('button', { name: t.ask.start })).toHaveProperty('disabled', false);
    expect(fake.calls.some((c) => c.body.operation === 'syntax_check' && c.body.context === 'rule')).toBe(true);
  });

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
    fireEvent.change(await within(panel).findByLabelText(t.ask.label), { target: { value: SENTENCE } });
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
    fireEvent.change(await within(panel).findByLabelText(t.ask.label), { target: { value: 'Flag the conveyor' } });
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
    fireEvent.change(await within(panel).findByLabelText(t.ask.label), { target: { value: SENTENCE } });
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
    expect(await within(panel).findByText(en.r2.askWhy(en.r2.askMissing))).toBeTruthy();
  });

  it('says why Ask cannot answer when no provider is set up, and links to Settings › Ask', async () => {
    await onRules({ 'look:ask_setup': ok(askOff) });
    const panel = screen.getByRole('complementary', { name: en.ask });
    expect(await within(panel).findByText(en.r2.askWhy('No Ask provider is set up'))).toBeTruthy();
    expect(within(panel).getByRole('link', { name: en.r2.askSetUp }).getAttribute('href')).toBe('#/settings?section=ask');
    expect(within(panel).queryByLabelText(t.ask.label)).toBeNull();
  });

  it('attaches text files and sends them with the same question; a file it cannot take is said, not sent', async () => {
    const kept = { digest: 'ef'.repeat(32), name: 'pumps.txt', media_type: 'text/plain', bytes: 25, by: 'engineer', at_ms: NOW };
    const { fake } = await onRules({
      '/v1/uploads': (body) => (body.text === 'Pump 1 trips above 80 C.' ? { status: 200, body: kept } : { status: 400, body: { error: 'invalid_request', message: '' } }),
      '/v1/ask/start': ok({ id: 'ask-3' }),
      '/v1/ask/draft': ok(drafting()),
    });
    const panel = screen.getByRole('complementary', { name: en.ask });
    const input = await within(panel).findByLabelText(t.ask.attach);
    fireEvent.change(input, { target: { files: [new File(['%PDF-1.7'], 'drawing.pdf', { type: 'application/pdf' })] } });
    expect(await within(panel).findByText(t.ask.notText('drawing.pdf'))).toBeTruthy();
    fireEvent.change(input, { target: { files: [new File(['x'.repeat(askClaude.upload_bytes + 1)], 'big.txt', { type: 'text/plain' })] } });
    expect(await within(panel).findByText(t.ask.tooLarge('big.txt', askClaude.upload_bytes))).toBeTruthy();
    expect(fake.calls.filter((c) => c.path === '/v1/uploads')).toHaveLength(0);
    fireEvent.change(input, { target: { files: [new File(['Pump 1 trips above 80 C.'], 'pumps.txt', { type: 'text/plain' })] } });
    const files = await within(panel).findByRole('list', { name: t.ask.attached });
    expect(within(files).getByText('pumps.txt')).toBeTruthy();
    fireEvent.change(await within(panel).findByLabelText(t.ask.label), { target: { value: SENTENCE } });
    fireEvent.click(within(panel).getByRole('button', { name: t.ask.start }));
    await waitFor(() => { expect(fake.calls.some((c) => c.path === '/v1/ask/start')).toBe(true); });
    expect(fake.calls.find((c) => c.path === '/v1/ask/start')?.body).toEqual({ sentence: SENTENCE, attachments: [kept.digest] });
    await waitFor(() => { expect(within(panel).queryByRole('list', { name: t.ask.attached })).toBeNull(); });
  });
});
