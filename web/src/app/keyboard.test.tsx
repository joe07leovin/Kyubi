// The six goal steps of the slice with the keyboard only: Tab, Shift+Tab, Enter, Space, typing.
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent, { type UserEvent } from '@testing-library/user-event';
import { computeAccessibleName } from 'dom-accessibility-api';
import { beforeEach, describe, expect, it } from 'vitest';
import type { ReadingsView, UnsureTag } from '../api/types';
import { en } from '../strings/en';
import { fakeEngine, ok, settings } from '../test/fakeEngine';
import { NOW, liveReading, plant, sources, tag, unsure, machines, machineMeasures } from '../test/samples';
import { App } from './App';

const MAX_TABS = 80;
// The full six-goal keyboard journey, distinct from the one-second page-turn budget.
const JOURNEY_TIMEOUT_MS = 10_000;

/** Press Tab (or Shift+Tab) until the control with this name has the focus. */
async function tabTo(user: UserEvent, name: string, back = false) {
  for (let i = 0; i < MAX_TABS; i += 1) {
    const at = document.activeElement;
    if (at instanceof HTMLElement && at !== document.body && computeAccessibleName(at) === name) {
      return;
    }
    await user.tab({ shift: back });
  }
  throw new Error(`no control named "${name}" within ${String(MAX_TABS)} presses of Tab`);
}

beforeEach(() => {
  window.sessionStorage.clear();
  window.location.hash = '#/';
});

describe('the six goal steps by keyboard alone', () => {
  it('logs in, reads sources and readings, opens the plant, confirms and corrects, and sees the meaning', async () => {
    // Exercise the real focus order without test-driver delays between keystrokes.
    const user = userEvent.setup({ delay: null });
    const meaning = 'Plant/Press 1/door closed';
    let open: UnsureTag[] = [tag('TT101_PV', { look_alikes: 0 }), tag('M7', { problems: ['`signal`: required value is empty'] })];
    let mapped = false;
    const readingsNow = (): ReadingsView => ({
      total: 1,
      not_tracked: 0,
      replaying: null,
      page: { next: null, items: [{ ...liveReading, point: 'press-1 M:7', parts: mapped ? ['Plant', 'Press 1', 'door closed'] : ['press-1 M:7'], meaning: mapped ? meaning : null }] },
    });
    const tree = { ...plant, page: { next: null, items: [{ measures: 1, id: 'n1', level: 'site', label: 'Plant', class: null, children: 1 }] } };
    const child = { ...plant, page: { next: null, items: [{ measures: 1, id: 'n2', level: 'machine', label: 'Press 1', class: null, children: 0 }] } };
    const fake = fakeEngine({
      // The keyboard journey exercises mutation invalidation, not a polling stress loop.
      'look:screens': ok({ ...settings, refresh_ms: 60_000 }),
      'look:sources': ok(sources),
      'look:readings': () => ({ status: 200, body: readingsNow() }),
      'look:unsure': () => ({ status: 200, body: unsure(open) }),
      'look:machines': ok(machines), 'look:measures': ok(machineMeasures),
      'look:plant': (b) => ({ status: 200, body: b.parent === 'n1' ? child : tree }),
      'look:unknown_words': ok({ items: [], next: null }),
      '/v1/context/review': (b) => {
        const edited = JSON.stringify(b.edit);
        open = open.filter((t) => !edited.includes(`"address":"${t.tag.address}"`));
        mapped = open.length === 0;
        return { status: 200, body: { state: 'ready', value: { digest: 'd', expires_at_ms: 1, approval_required: false } } };
      },
      '/v1/context/apply': ok({ id: 'job' }),
      '/v1/jobs/progress': ok({ state: 'complete', result: null }),
    });
    render(<App fetcher={fake.fetcher} now={() => NOW} />);

    // Log in.
    await tabTo(user, en.login.token);
    await user.keyboard('good-token{Enter}');
    await screen.findByRole('navigation', { name: en.nav.label });

    // 1 and 2: sources and whether each reads (the Site), latest readings with meaning, unit and
    // quality (the source's Signals).
    await tabTo(user, en.nav.site, true);
    await user.keyboard('{Enter}');
    await tabTo(user, en.site.open('press-1'));
    await user.keyboard('{Enter}');
    expect(await screen.findByText('press-1 M:7')).toBeTruthy();
    expect(screen.getByText('degC')).toBeTruthy();

    // 3: the machine inventory, grouped by its supplied place.
    await tabTo(user, en.nav.model);
    await user.keyboard('{Enter}');
    await tabTo(user, en.model.select('Press 1'));
    await user.keyboard('{Enter}');
    expect(await screen.findByRole('heading', { name: 'Press 1' })).toBeTruthy();

    await tabTo(user, en.model.namingTab(2), true);
    await user.keyboard('{Enter}');
    await screen.findByText('TT101_PV');

    // 4 and 5: an unsure tag, confirmed after the question.
    await tabTo(user, en.model.confirm);
    await user.keyboard('{Enter}');
    const dialog = screen.getByRole('dialog', { name: en.model.sureTitle('TT101_PV') });
    expect(document.activeElement).toBe(within(dialog).getByRole('button', { name: en.model.confirm }));
    await user.keyboard('{Enter}');
    expect(await screen.findByRole('status', { name: en.model.done })).toBeTruthy();
    await waitFor(() => {
      expect(screen.queryByText('TT101_PV')).toBeNull();
    });

    // 5: a tag that needs a correction: Correct, type the value, Enter, confirm.
    await tabTo(user, en.model.correct);
    await user.keyboard('{Enter}');
    await waitFor(() => {
      expect(document.activeElement).toBe(screen.getByLabelText('Machine'));
    });
    await user.keyboard('{Control>}a{/Control}Press 1{Enter}');
    await user.keyboard('{Enter}');
    expect(await screen.findByText(en.model.unsureEmpty)).toBeTruthy();

    // 6: the reading now shows at its place in the model (the engine's parts follow the meaning).
    await tabTo(user, en.nav.site);
    await user.keyboard('{Enter}');
    await tabTo(user, en.site.open('press-1'));
    await user.keyboard('{Enter}');
    expect(await screen.findByText('door closed')).toBeTruthy();
  }, JOURNEY_TIMEOUT_MS);
});
