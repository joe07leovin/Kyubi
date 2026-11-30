// The six goal steps of the slice with the keyboard only: Tab, Shift+Tab, Enter, Space, typing.
import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent, { type UserEvent } from '@testing-library/user-event';
import { computeAccessibleName } from 'dom-accessibility-api';
import { beforeEach, describe, expect, it } from 'vitest';
import contract from '../api/contract.json';
import type { ReadingsView } from '../api/types';
import { en } from '../strings/en';
import { fakeEngine, ok, settings } from '../test/fakeEngine';
import { NOW, liveReading, plant, sources, machines, machineMeasures } from '../test/samples';
import { App } from './App';

const MAX_TABS = 80;
// The full six-goal keyboard journey, distinct from the one-second page-turn budget.
const JOURNEY_TIMEOUT_MS = 10_000;

/** Press Tab (or Shift+Tab) until the control with this name has the focus. */
/** Tab to the Site's box for `id` (its own name is the box's whole text) and pick it. */
async function pickBox(user: UserEvent, id: string) {
  for (let i = 0; i < MAX_TABS; i += 1) {
    const at = document.activeElement;
    if (at instanceof HTMLElement && at.closest(`[data-flow-box="${id}"]`) !== null) {
      await user.keyboard('{Enter}');
      return;
    }
    await user.tab();
  }
  throw new Error(`no box ${id} within ${String(MAX_TABS)} presses of Tab`);
}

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
    const [fitting, missing] = contract.tag_pattern.rows.items;
    if (!fitting || !missing) { throw new Error('The journey needs a fitting tag and an unplaced tag'); }
    let open = [fitting, missing];
    let mapped = false;
    let reviewed = '';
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
      'look:tag_pattern': (b) => {
        const items = b.show === 'fit' ? open.filter((row) => row.fits) : open;
        const fit = open.filter((row) => row.fits).length;
        return { status: 200, body: { ...contract.tag_pattern, evidence: [], missing: [], total: 2, waiting: open.length, fit, group_counts: { fit, needs: open.length - fit }, rows: { items, next: null } } };
      },
      'look:machines': ok(machines), 'look:measures': ok(machineMeasures),
      'look:plant': (b) => ({ status: 200, body: b.parent === 'n1' ? child : tree }),
      'look:unknown_words': ok({ items: [], next: null }),
      '/v1/context/review': (b) => {
        reviewed = JSON.stringify(b.edit);
        return { status: 200, body: { state: 'ready', value: { digest: 'd', expires_at_ms: 1, approval_required: false } } };
      },
      '/v1/context/apply': () => {
        const corrected = reviewed.includes(missing.tag.address) && reviewed.includes('Press 1');
        open = open.filter((row) => corrected ? row !== missing : row !== fitting);
        mapped = corrected && open.length === 0;
        return { status: 200, body: { id: 'job' } };
      },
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
    // The Site opens on the failing source (press-2); press-1 is picked by keyboard first.
    await pickBox(user, 'source:press-1');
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

    await tabTo(user, en.tags.waiting(2), true);
    await user.keyboard('{Enter}');
    const table = await screen.findByRole('table', { name: en.tags.waiting(2) });
    expect(within(table).getByText(fitting.name)).toBeTruthy();
    expect(window.location.hash).toContain('/site?tab=tags');

    // Confirm the fitting row, then supply the missing place for the other row.
    await tabTo(user, en.tags.placeTags(1));
    await user.keyboard('{Enter}');
    const dialog = screen.getByRole('dialog');
    expect(document.activeElement).toBe(within(dialog).getByRole('button', { name: en.tags.placeTags(1) }));
    await user.keyboard('{Enter}');
    await waitFor(() => { expect(screen.queryByRole('checkbox', { name: en.tags.select(fitting.name) })).toBeNull(); });
    await tabTo(user, en.tags.choosePlace);
    await user.keyboard('{Enter}');
    await tabTo(user, 'Equipment');
    await user.keyboard('Press 1');
    await tabTo(user, en.tags.placeTags(1));
    await user.keyboard('{Enter}');
    await screen.findByText(en.tags.noRows);

    expect(fake.calls.filter((call) => call.path === '/v1/context/review').map((call) => call.body.edit)).toMatchObject([
      { edit: 'place', tags: [], count: 1, digest: contract.tag_pattern.fit_digest },
      { edit: 'place', tags: [missing.tag], count: 1, cells: { equipment: 'Press 1' } },
    ]);

    // 6: the reading now shows at its place in the model (the engine's parts follow the meaning).
    await tabTo(user, en.nav.site);
    await user.keyboard('{Enter}');
    await pickBox(user, 'source:press-1');
    await tabTo(user, en.site.open('press-1'));
    await user.keyboard('{Enter}');
    expect(await screen.findByText('door closed')).toBeTruthy();
  }, JOURNEY_TIMEOUT_MS);
});
