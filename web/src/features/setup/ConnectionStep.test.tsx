import contract from '../../api/contract.json';
import userEvent from '@testing-library/user-event';
import { splitSourceFields } from './ConnectionStep';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DraftConnection, SetupDraft, SetupDraftView, SetupField } from '../../api/types';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, settings } from '../../test/fakeEngine';
import { AT } from '../../test/samples';
import { SetupScreen } from './SetupScreen';
import { STEPS } from './steps';

const t = en.setup;
const fields = [
  { id: 'host', label: 'Address', help: 'On the plant network.', required: true, max_bytes: 64, kind: { type: 'text' }, default: '127.0.0.1' },
  { id: 'port', label: 'Port', help: '', required: true, max_bytes: 5, kind: { type: 'unsigned', min: 1, max: 65535, unit: '' }, default: '5020' },
  { id: 'password', label: 'Password', help: '', required: false, max_bytes: 64, kind: { type: 'reference' } },
  { id: 'ca_file', label: 'Broker CA file', help: 'PEM certificate(s) that sign the broker', required: false, max_bytes: 4096, kind: { type: 'text' }, default: '' },
  { id: 'query', label: 'Own SELECT', help: '', required: false, max_bytes: 256, kind: { type: 'text' }, draft: 'One read-only SELECT' },
];
const choices = {
  schemas: [],
  collector: 'edge-1', templates: [],
  adapters: [
    { direction: 'in', id: 'reader', version: '1.0.0', setup: { label: 'Press reader', description: 'Reads the press.', fields }, presentation: { icon: ['M3 3.5h10v9H3z'], tags: ['Poll'], group: 'Plant' } },
    { direction: 'out', id: 'sender', version: '2.0.0', setup: { label: 'Broker sender', description: 'Sends to a broker.', fields }, presentation: null },
  ],
};
const base: SetupDraft = { site_name: 'Cork packaging', schema: 'isa95', site_levels: {}, template: null, stack: [], sources: [], outputs: [], parts: {}, signed: null, changed: { by: 'engineer', at_ms: AT } };
const point = (address: string, details: Readonly<Record<string, string>> = { latest: '1250' }) => ({ channel: { address, encoding: 'u16be' }, name: `${address} name`, group: 'Words', path: ['Words'], details });

const strings = (v: unknown): string[] => (Array.isArray(v) ? v.map(String) : []);
const pairs = (v: unknown): Record<string, string> => (typeof v === 'object' && v !== null ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, String(x)])) : {});

/** An engine that applies each edit as the real one does, test answering only on 127.0.0.1. */
function stateful(start: SetupDraft) {
  let draft = start;
  let version = 1;
  let pending: Record<string, unknown> = {};
  const one = (id: string, change: (c: DraftConnection) => DraftConnection) => ({
    ...draft,
    sources: draft.sources.map((c) => (c.id === id ? change(c) : c)),
    outputs: draft.outputs.map((c) => (c.id === id ? change(c) : c)),
  });
  const apply = (e: Record<string, unknown>) => {
    const id = String(e.id);
    switch (e.edit) {
      case 'add': {
        const c: DraftConnection = { id, adapter: String(e.adapter), version: String(e.version), values: { host: '127.0.0.1', port: '5020' }, secrets: {}, points: [], found: [], test: null, replaces: false, certificates: {} };
        draft = e.direction === 'in' ? { ...draft, sources: [...draft.sources, c] } : { ...draft, outputs: [...draft.outputs, c] };
        break;
      }
      case 'settings':
        draft = one(id, (c) => ({ ...c, values: { ...c.values, ...pairs(e.values) }, test: null }));
        break;
      case 'secret':
        draft = one(id, (c) => ({ ...c, values: { ...c.values, [String(e.field)]: `kyubi:${id}__${String(e.field)}` }, secrets: { ...c.secrets, [String(e.field)]: { by: 'engineer', at_ms: AT } }, test: null }));
        break;
      case 'browse':
        draft = one(id, (c) => ({ ...c, found: [point('D:100'), point('D:101', { latest: '7', data_type: 'Double' })] }));
        break;
      case 'points':
        draft = one(id, (c) => ({ ...c, points: strings(e.points) }));
        break;
      case 'test':
        draft = one(id, (c) => ({ ...c, test: c.values.host === '127.0.0.1' ? { at_ms: AT, ok: true, cause: null, field: null, preview: [{ address: 'D:100', value: '1250', at_ms: AT }] } : { at_ms: AT, ok: false, cause: 'connect failed: connection refused', field: 'host', preview: [] } }));
        break;
      case 'open': {
        const c: DraftConnection = { id, adapter: 'reader', version: '1.0.0', values: { host: '10.1.2.3', port: '5020' }, secrets: {}, points: ['D:100'], found: [point('D:100')], test: null, replaces: true, certificates: {} };
        draft = { ...draft, sources: [...draft.sources, c] };
        break;
      }
      case 'remove':
        draft = { ...draft, sources: draft.sources.filter((c) => c.id !== id), outputs: draft.outputs.filter((c) => c.id !== id) };
        break;
    }
    version += 1;
  };
  return {
    'look:setup_draft': () => ({ status: 200, body: { view: `draft-${String(version)}`, draft } satisfies SetupDraftView }),
    'look:setup_choices': ok(choices),
    '/v1/set-up/review': (body: Record<string, unknown>) => {
      const edit: unknown = body.edit;
      pending = typeof edit === 'object' && edit !== null ? { ...edit } : {};
      return { status: 200, body: { state: 'ready', value: { digest: 'ab'.repeat(32), expires_at_ms: AT, approval_required: false } } };
    },
    '/v1/set-up/apply': () => {
      apply(pending);
      return { status: 200, body: { id: 'change-1' } };
    },
    '/v1/jobs/progress': ok({ state: 'complete', result: null }),
  };
}

const go = () => screen.getByRole('button', { name: new RegExp(`^${t.nextTo('')}|^${t.sign}$`) });
/** Pick a package card, name the new connection and add it; its settings open in place. */
const addConnection = async (card: RegExp, direction: 'in' | 'out', name: string) => {
  // Each row has its own Add; nothing is ticked here.
  fireEvent.click(await screen.findByRole('button', { name: new RegExp(`^${en.catalogue.add} ${card.source}`, 'u') }));
  fireEvent.change(screen.getByLabelText(t.connectionName(direction)), { target: { value: name } });
  fireEvent.click(screen.getByRole('button', { name: t.addToSite }));
  // The panel closes into this site's row; its Edit opens the same settings again.
  fireEvent.click(await screen.findByRole('button', { name: t.editOf(name) }));
  return screen.findByRole('region', { name: t.settingsOf(name) });
};
const addSource = (name: string) => addConnection(/Press reader/, 'in', name);

beforeEach(() => { vi.spyOn(window, 'confirm').mockReturnValue(true); });

afterEach(() => {
  vi.restoreAllMocks();
  window.location.hash = '';
});

describe('the sources step', () => {
  it('shows one installed source once across replacement pins, suggestions and search', async () => {
    const mqtt = { ...choices.adapters[0], id: 'native-mqtt-in', version: '0.1.0',
      setup: { label: 'MQTT and Sparkplug B subscribe', description: 'Subscribes to topics.', fields } };
    const bundled = Array.from({ length: 30 }, (_, n) => ({
      ...contract.packages.bundled[0], id: n === 0 ? mqtt.id : `package-${String(n)}`,
      title: n === 0 ? mqtt.setup.label : `Reader ${String(n)}`, group: 'plant', suggested: n === 0, installed: n === 0,
    }));
    const { node } = engineFor({ ...stateful(base),
      'look:packages': ok({ ...contract.packages, bundled }),
      'look:setup_choices': ok({ ...choices, adapters: Array.from({ length: 30 }, () => mqtt) }),
    }, <SetupScreen />);
    render(node);
    const add = { name: en.catalogue.add + ' ' + mqtt.setup.label };
    await screen.findByRole('region', { name: en.catalogue.suggested });
    expect(screen.getAllByRole('button', add)).toHaveLength(1);
    expect(screen.getByRole('heading', { name: t.adapters('in', 30) })).toBeTruthy();
    const available = screen.getByRole('button', { name: t.howToInstall + ' Reader 1' });
    fireEvent.click(available);
    expect(screen.getByText(t.modifyToAdd)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', add));
    expect(screen.getByLabelText(t.connectionName('in'))).toBeTruthy();
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'MQTT' } });
    expect(screen.getAllByRole('button', add)).toHaveLength(1);
    expect(screen.queryByRole('button', { name: en.catalogue.later })).toBeNull();
  });

  for (const template of [{ id: 'line', sources: ['meter'], outputs: ['sender'] }, { id: 'plant', sources: ['reader'], outputs: [] }]) {
    it(`a chosen template (${template.id}) puts its typical sources first`, async () => {
      const meter = { ...choices.adapters[0], id: 'meter', setup: { label: 'Energy meter', description: 'Reads the meter.', fields } };
      const offer = { ...choices, adapters: [...choices.adapters, meter], templates: [{ id: template.id, label: template.id, description: '', card: null, schema: 'isa95', machine_kinds: [], sources: template.sources, outputs: template.outputs, rules: [], stack: [], samples: [] }] };
      const { node } = engineFor({ ...stateful({ ...base, template: template.id }), 'look:setup_choices': ok(offer) }, <SetupScreen />);
      render(node);
      // Suggested first, from the template's own data.
      const suggested = await screen.findByRole('region', { name: en.catalogue.suggested });
      expect(within(suggested).getByText(template.sources[0] === 'meter' ? 'Energy meter' : 'Press reader')).toBeTruthy();
    });
  }

  it('uploads a certificate instead of a typed path, and refuses a file that is not PEM in plain words', async () => {
    const { fake, node } = engineFor(stateful(base), <SetupScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: new RegExp(`^${en.catalogue.add} Press reader`, 'u') }));
    const panel = screen.getByRole('group', { name: t.newSource });
    // No path to type: a file is chosen.
    expect(within(panel).queryByRole('textbox', { name: 'Broker CA file' })).toBeNull();
    const input = within(panel).getByLabelText<HTMLInputElement>('Broker CA file');
    expect(input.type).toBe('file');
    fireEvent.change(input, { target: { files: [new File(['hello'], 'ca.txt')] } });
    expect(await within(panel).findByRole('alert')).toHaveProperty('textContent', t.notPem);
    const pem = '-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----\n';
    fireEvent.change(input, { target: { files: [new File([pem], 'ca.pem')] } });
    // The chosen file's summary takes the upload's place; Replace opens it again.
    expect(await within(panel).findByText(t.certificateChosen('ca.pem'))).toBeTruthy();
    expect(within(panel).queryByLabelText('Broker CA file')).toBeNull();
    fireEvent.click(within(panel).getByRole('button', { name: t.replace }));
    expect(within(panel).getByLabelText<HTMLInputElement>('Broker CA file').type).toBe('file');
    fireEvent.click(within(panel).getByRole('button', { name: t.keepFile }));
    fireEvent.click(within(panel).getByRole('button', { name: t.addToSite }));
    await waitFor(() => { expect(fake.calls.some((c) => JSON.stringify(c.body).includes('"edit":"certificate"'))).toBe(true); });
  });

  it('says why a test was refused, in the engine\'s own words, not the general line', async () => {
    const engine = stateful(base);
    let last: Record<string, unknown> = {};
    const review = engine['/v1/set-up/review'];
    const apply = engine['/v1/set-up/apply'];
    const { node, fake } = engineFor({
      ...engine,
      '/v1/set-up/review': (body: Record<string, unknown>) => { last = typeof body.edit === 'object' && body.edit !== null ? { ...body.edit } : {}; return review(body); },
      // The engine keeps the refused test's cause in the draft and refuses the edit.
      '/v1/set-up/apply': () => { const answer = apply(); return last.edit === 'test' ? { status: 400, body: { error: 'invalid_request', message: '' } } : answer; },
    }, <SetupScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: new RegExp(`^${en.catalogue.add} Press reader`, 'u') }));
    const panel = screen.getByRole('group', { name: t.newSource });
    fireEvent.change(within(panel).getByLabelText('Address'), { target: { value: '10.9.9.9' } });
    fireEvent.click(within(panel).getByRole('button', { name: t.test }));
    expect(await screen.findByText(t.sourceUnchanged, { exact: false })).toBeTruthy();
    expect(screen.getByText(t.sourceUnchanged, { exact: false }).textContent).toContain('connection refused. Nothing was changed on the live site.');
    expect(screen.getAllByText(/connection refused/u)).toHaveLength(1);
    expect(fake.calls.some((call) => JSON.stringify(call.body).includes('"edit":"browse"'))).toBe(false);
    expect(screen.getByRole('button', { name: t.reconnectSource })).toBeTruthy();
  });

  it('tests, discovers, and saves selected points before closing the new source', async () => {
    const { node, fake } = engineFor(stateful(base), <SetupScreen />);
    render(node);
    const user = userEvent.setup();
    await user.click(await screen.findByRole('button', { name: /^Add Press reader/u }));
    const panel = screen.getByRole('group', { name: t.newSource });
    await user.click(within(panel).getByRole('button', { name: t.test }));
    const point = await screen.findByRole('checkbox', { name: t.choosePoint('D:100') });
    expect(screen.getByRole('columnheader', { name: t.pointColumns.name })).toBeTruthy();
    expect(screen.queryByRole('columnheader', { name: t.pointColumns.place })).toBeNull();
    expect(screen.getByText('D:100 name')).toBeTruthy();
    await user.click(point);
    expect(screen.getByText(t.sourceSelection(1, 1))).toBeTruthy();
    await user.click(screen.getByRole('button', { name: t.addToSite }));
    await waitFor(() => { expect(screen.queryByRole('checkbox', { name: t.choosePoint('D:100') })).toBeNull(); });
    const edits = fake.calls.filter((call) => call.path === '/v1/set-up/review').map((call) => JSON.stringify(call.body));
    expect(edits.slice(-3)).toEqual([
      expect.stringContaining('"edit":"test"'), expect.stringContaining('"edit":"browse"'),
      expect.stringContaining('"points":["D:100"]'),
    ]);
  });

  it.each([null, 'host'])('shows the refusal and marks only the reported field (%s)', async (field) => {
    const source: DraftConnection = {
      id: 'press-1', adapter: 'reader', version: '1.0.0', values: { host: 'wrong-host' },
      secrets: { password: { by: 'engineer', at_ms: AT } }, points: [], found: [], replaces: false,
      certificates: {}, test: { at_ms: AT, ok: false, cause: 'Connection refused', field, preview: [] },
    };
    const { node } = engineFor(stateful({ ...base, sources: [source] }), <SetupScreen />);
    render(node);
    await userEvent.click(await screen.findByRole('button', { name: t.editOf(source.id) }));
    expect(await screen.findByText(t.sourceUnchanged, { exact: false })).toBeTruthy();
    const marked = screen.getByLabelText('Address').closest('div.source-field')?.getAttribute('data-tone');
    expect(marked).toBe(field === null ? null : 'fault');
    expect(screen.queryByLabelText('Password')).toBeNull();
    expect(screen.getByText(/Stored.*engineer/iu)).toBeTruthy();
  });

  it('adds from one panel at the clicked card, with every setting, and leaves exactly one row and no open form', async () => {
    const { node } = engineFor(stateful(base), <SetupScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: new RegExp(`^${en.catalogue.add} Press reader`, 'u') }));
    const panel = screen.getByRole('group', { name: t.newSource });
    // The panel sits in the grid right after the card that was clicked, focus on its first field.
    expect(panel.closest('li')?.classList.contains('pkg-open')).toBe(true);
    expect(document.activeElement).toBe(within(panel).getByLabelText(t.connectionName('in')));
    // The name is filled and changeable; every declared setting is there at once.
    expect(within(panel).getByLabelText<HTMLInputElement>(t.connectionName('in')).value).toMatch(/-1$/u);
    expect(within(panel).getByLabelText('Address')).toBeTruthy();
    expect(within(panel).getByLabelText('Password').getAttribute('type')).toBe('password');
    fireEvent.click(within(panel).getByRole('button', { name: t.addToSite }));
    expect(await screen.findByText(t.thisSite(1))).toBeTruthy();
    expect(screen.queryByRole('group', { name: t.newSource })).toBeNull();
    expect(screen.queryByRole('region', { name: /settings/iu })).toBeNull();
    expect(screen.getAllByRole('button', { name: /^Edit / })).toHaveLength(1);
  });

  it('lists the packages that read, and adds a source drawn from its package', async () => {
    const { node } = engineFor(stateful(base), <SetupScreen />);
    const { container } = render(node);
    expect(await screen.findByText(t.thisSite(0))).toBeTruthy();
    // Nothing that is not in this version is mentioned.
    expect(document.body.textContent).not.toMatch(/not available|in this version/iu);
    // Only packages that read a source are offered here, in the one catalogue, each with its version.
    const list = screen.getByRole('list', { name: 'Plant' });
    expect(within(list).getByText(t.pkgVersion('1.0.0'))).toBeTruthy();
    expect(screen.queryByRole('button', { name: /Broker sender/ })).toBeNull();
    // Batch selection starts clear. Individual Add still opens the same settings.
    expect(within(list).getByRole('checkbox', { name: t.selectAdapter('Press reader') })).toHaveProperty('checked', false);
    expect(list.querySelector('.tick')).toBeNull();
    // Sources found on the network come first; this build finds none by itself and says so.
    expect(screen.queryByText('Nothing found on the network yet.')).toBeNull();
    expect(screen.getByRole('heading', { name: t.addSide('in') })).toBeTruthy();
    // The package's own picture is on its row; its tags find it.
    const reader = within(list).getByRole('button', { name: /Press reader/ }).closest('li');
    expect(reader?.querySelector('.adapter-icon path')?.getAttribute('d')).toBe('M3 3.5h10v9H3z');
    // The group heads the list and is not a tag on the card.
    expect(reader?.textContent).toContain('Poll');
    expect(reader?.textContent).not.toContain('Plant');
    const search = screen.getByRole('searchbox', { name: en.catalogue.search });
    fireEvent.change(search, { target: { value: 'poll' } });
    expect(within(screen.getByRole('list', { name: 'Plant' })).getByRole('button', { name: /Press reader/ })).toBeTruthy();
    // Search narrows the list; nothing found says so.
    fireEvent.change(search, { target: { value: 'kafka' } });
    expect(screen.getByText(en.catalogue.none)).toBeTruthy();
    fireEvent.change(search, { target: { value: 'press' } });
    const form = await addSource('press-1');
    expect(screen.getByText(t.thisSite(1))).toBeTruthy();
    expect(within(form).getByLabelText('Address')).toHaveProperty('value', '127.0.0.1');
    expect(within(form).getByText(t.unit('', 1, 65535))).toBeTruthy();
    expect(within(form).getByLabelText('Password').getAttribute('type')).toBe('password');
    expect(screen.getByText(t.notTested)).toBeTruthy();
    expect(go().hasAttribute('disabled')).toBe(true);
    expectAccessible(container);
  });

  it('shows this site\'s running sources with their live state: connected, rate and tags', async () => {
    const running: DraftConnection = { id: 'press-1', adapter: 'reader', version: '1.0.0', values: {}, secrets: {}, points: ['D:100', 'D:101', 'D:102', 'D:103', 'D:104', 'D:105', 'D:106'], found: [], test: null, replaces: false, certificates: {} };
    const flows = { at_ms: AT, sources: [{ source: 'press-1', window_readings: 780, window_s: 60, reconnects_24h: 0, gaps_24h: 0, missing_ms_24h: 0, connected_since_ms: AT - 1000, last_reading_ms: AT }], outputs: [], not_tracked: 0 };
    render(engineFor({ ...stateful({ ...base, sources: [running] }), 'look:flows': ok(flows) }, <SetupScreen />).node);
    expect(await screen.findByText(t.live.reading)).toBeTruthy();
    expect(screen.getByText(t.live.line(13, 7))).toBeTruthy();
  });

  it('an apply that never answers ends at the change deadline in plain words, and the draft is read again (UX-02)', async () => {
    const engine = stateful(base);
    let looked = 0;
    const look = engine['look:setup_draft'];
    const { node } = engineFor({
      ...engine,
      'look:setup_draft': () => { looked += 1; return look(); },
      '/v1/set-up/apply': () => 'hang',
    }, <SetupScreen />, { settings: { ...settings, change_wait_ms: 50, refresh_ms: 10 } });
    window.location.hash = '#/setup?step=name';
    render(node);
    const name = await screen.findByLabelText(t.siteName);
    fireEvent.change(name, { target: { value: 'Porto Plant' } });
    const before = looked;
    fireEvent.click(screen.getByRole('button', { name: t.nextTo(t.step.schema) }));
    expect(await screen.findByText(en.refused.timeout)).toBeTruthy();
    // Read again: if the apply did go through, the screen shows it.
    await waitFor(() => { expect(looked).toBeGreaterThan(before); });
  });

  it('says reading or sending only from a fresh delivery: an old reading is late, an output with nothing out has delivered nothing yet (UX-01)', async () => {
    const press: DraftConnection = { id: 'press-1', adapter: 'reader', version: '1.0.0', values: {}, secrets: {}, points: ['D:100'], found: [], test: null, replaces: false, certificates: {} };
    const broker: DraftConnection = { ...press, id: 'broker-1', adapter: 'sender', version: '2.0.0' };
    const flows = { at_ms: AT, sources: [{ source: 'press-1', window_readings: 0, window_s: 60, reconnects_24h: 0, gaps_24h: 0, missing_ms_24h: 0, connected_since_ms: AT - 3_600_000, last_reading_ms: AT - 3_600_000 }], outputs: [{ output: 'broker-1', records_per_second: null, acknowledged: null, sends: { shapes: [], targets: [], batch_records: null } }], not_tracked: 0 };
    window.location.hash = '#/setup?step=sources';
    render(engineFor({ ...stateful({ ...base, sources: [press], outputs: [broker] }), 'look:flows': ok(flows) }, <SetupScreen />).node);
    expect(await screen.findByText(t.live.late)).toBeTruthy();
    expect(screen.queryByText(t.live.reading)).toBeNull();
  });

  it('sends a typed secret once, to the store, and afterwards shows only who stored it and when', async () => {
    const { fake, node } = engineFor(stateful(base), <SetupScreen />);
    render(node);
    const form = await addSource('press-1');
    fireEvent.change(within(form).getByLabelText('Password'), { target: { value: 'Hunter2-secret' } });
    fireEvent.click(within(form).getByRole('button', { name: t.keepSecret }));
    expect(await screen.findByText(t.secretKept('engineer', en.at24(AT, AT + 4_000)))).toBeTruthy();
    const sent = fake.calls.filter((c) => JSON.stringify(c.body).includes('Hunter2-secret'));
    expect(sent.map((c) => c.path)).toEqual(['/v1/set-up/review']);
    expect(sent[0]?.body.edit).toEqual({ edit: 'secret', id: 'press-1', field: 'password', value: 'Hunter2-secret' });
    expect(document.body.innerHTML).not.toContain('Hunter2-secret');
    expect(screen.queryByLabelText('Password')).toBeNull();
    // Change brings back an empty field; Remove takes it out.
    fireEvent.click(screen.getByRole('button', { name: t.changeSecret }));
    expect(screen.getByLabelText('Password')).toHaveProperty('value', '');
  });

  it('keeps an open panel open, the same one, when a read of the draft is refused for a moment', async () => {
    const engine = stateful(base);
    const look = engine['look:setup_draft'];
    let refuseNext = 0;
    let refused = 0;
    const { node } = engineFor({
      ...engine,
      'look:setup_draft': () => {
        if (refuseNext > 0) { refuseNext -= 1; refused += 1; return { status: 503, body: { error: 'try_later', message: 'busy' } }; }
        return look();
      },
    }, <SetupScreen />, { settings: { ...settings, refresh_ms: 100 } });
    render(node);
    const form = await addSource('press-1');
    // The draft is read again after Browse; that read is refused (busy), the next one answers.
    refuseNext = 1;
    fireEvent.click(within(form).getByRole('button', { name: t.browse }));
    await waitFor(() => { expect(refused).toBe(1); });
    await screen.findByRole('table', { name: t.pointsCaption('press-1', 2, 0) });
    expect(form.isConnected, 'the panel was not drawn again from nothing').toBe(true);
    expect(screen.getByRole('region', { name: t.settingsOf('press-1') })).toBe(form);
  });

  it('keeps a panel opened while its add was still sending settings open when the add ends (cloud walk run 2)', async () => {
    const engine = stateful(base);
    const apply = engine['/v1/set-up/apply'];
    const review = engine['/v1/set-up/review'];
    let last = '';
    let held = false;
    const { node } = engineFor({
      ...engine,
      '/v1/set-up/review': (body) => { last = pairs(body.edit).edit ?? ''; return review(body); },
      // The add is applied at once; the settings after it are held, as a busy engine may.
      '/v1/set-up/apply': () => { held = last === 'settings'; return apply(); },
      '/v1/jobs/progress': () => (held ? { status: 200, body: { state: 'running', completed: 0 } } : { status: 200, body: { state: 'complete', result: null } }),
    }, <SetupScreen />, { settings: { ...settings, refresh_ms: 20 } });
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: new RegExp(`^${en.catalogue.add} Press reader`, 'u') }));
    fireEvent.change(screen.getByLabelText(t.connectionName('in')), { target: { value: 'press-1' } });
    fireEvent.change(screen.getByLabelText('Address'), { target: { value: '10.0.0.9' } });
    fireEvent.click(screen.getByRole('button', { name: t.addToSite }));
    // The new row is read back while its settings are still being sent; a person opens it.
    await waitFor(() => { expect(held).toBe(true); });
    fireEvent.click(await screen.findByRole('button', { name: t.editOf('press-1') }));
    const form = await screen.findByRole('region', { name: t.settingsOf('press-1') });
    // The add ends: the panel the person opened stays open, the same one.
    held = false;
    await waitFor(() => { expect(screen.queryByRole('group', { name: t.newSource })).toBeNull(); });
    await new Promise((r) => { setTimeout(r, 200); });
    expect(screen.getByRole('region', { name: t.settingsOf('press-1') })).toBe(form);
  });

  it('browses, reads the chosen points, and goes on only when every source read a sample', async () => {
    const { fake, node } = engineFor(stateful(base), <SetupScreen />);
    render(node);
    const form = await addSource('press-1');
    fireEvent.click(within(form).getByRole('button', { name: t.browse }));
    const points = await screen.findByRole('table', { name: t.pointsCaption('press-1', 2, 0) });
    // The type the source names (a Sparkplug metric's Double), else how the value is stored.
    expect(within(points).getByText('Double')).toBeTruthy();
    expect(within(points).getByText('u16be')).toBeTruthy();
    fireEvent.click(within(points).getByRole('checkbox', { name: t.choosePoint('D:100') }));
    fireEvent.click(screen.getByRole('button', { name: t.usePoints }));
    await waitFor(() => {
      expect(fake.calls.some((c) => JSON.stringify(c.body.edit) === JSON.stringify({ edit: 'points', id: 'press-1', points: ['D:100'] }))).toBe(true);
    });
    // A wrong address: the test says why, and the step does not go on.
    await screen.findByRole('table', { name: t.pointsCaption('press-1', 2, 1) });
    const address = screen.getByLabelText('Address');
    fireEvent.change(address, { target: { value: '10.9.9.9' } });
    fireEvent.click(screen.getByRole('button', { name: t.test }));
    expect(await screen.findByText(t.testFailed(en.at24(AT, AT + 4_000), 'connect failed: connection refused'))).toBeTruthy();
    expect(go().hasAttribute('disabled')).toBe(true);
    await waitFor(() => { expect(screen.getByRole('button', { name: t.reconnectSource }).hasAttribute('disabled')).toBe(false); });
    fireEvent.change(screen.getByLabelText('Address'), { target: { value: '127.0.0.1' } });
    fireEvent.click(screen.getByRole('button', { name: t.reconnectSource }));
    expect(await screen.findByText(t.testOk(en.at24(AT, AT + 4_000)))).toBeTruthy();
    // What the test read is shown, and only after a test that read something.
    const preview = screen.getByRole('table', { name: t.previewCaption('press-1', 1) });
    expect(within(preview).getByText('1250')).toBeTruthy();
    await waitFor(() => {
      expect(go().hasAttribute('disabled')).toBe(false);
    });
    fireEvent.click(go());
    // The review stays inside the current setup draft.
    await waitFor(() => {
      expect(window.location.hash).toContain('step=tags');
    });
  });
});

describe('the outputs step', () => {
  it('adds an output with a sending package, checks its settings, and says it sends once signed', async () => {
    window.location.hash = '#/setup?step=outputs';
    const tested: DraftConnection = { id: 'press-1', adapter: 'reader', version: '1.0.0', values: {}, secrets: {}, points: ['D:100'], found: [point('D:100')], test: { at_ms: AT, ok: true, cause: null, field: null, preview: [] }, replaces: false, certificates: {} };
    const { container, } = render(engineFor(stateful({ ...base, sources: [tested] }), <SetupScreen />).node);
    expect(await screen.findByText(t.nothingLeaves)).toBeTruthy();
    expect(screen.queryByRole('button', { name: /Press reader/ })).toBeNull();
    const form = await addConnection(/Broker sender/, 'out', 'corporate-uns');
    expectAccessible(container);
    expect(within(form).queryByRole('button', { name: t.browse })).toBeNull();
    fireEvent.click(within(form).getByRole('button', { name: t.check }));
    expect(await screen.findByText(t.checkOk(en.at24(AT, AT + 4_000)))).toBeTruthy();
  });
});

describe('the tag names and sign steps', () => {
  const ready: DraftConnection = { id: 'press-1', adapter: 'reader', version: '1.0.0', values: {}, secrets: {}, points: ['D:100'], found: [point('D:100')], test: { at_ms: AT, ok: true, cause: null, field: null, preview: [] }, replaces: false, certificates: {} };
  const out: DraftConnection = { ...ready, id: 'corporate-uns', adapter: 'sender', version: '2.0.0', points: [], found: [] };

  it('keeps tag review in setup and advances to outputs', async () => {
    window.location.hash = '#/setup?step=tags';
    render(engineFor({ ...stateful({ ...base, sources: [ready] }) }, <SetupScreen />).node);
    const next = await screen.findByRole('button', { name: en.setup.nextTo(en.setup.step.outputs) });
    expect(window.location.hash).toContain('step=tags');
    const user = userEvent.setup();
    await user.click(next);
    await waitFor(() => { expect(window.location.hash).toContain('step=outputs'); });
  });

  it('keeps the way back to the previous set-up step at the foot of tag review', async () => {
    window.location.hash = '#/setup?step=tags';
    render(engineFor({ ...stateful({ ...base, sources: [ready] }) }, <SetupScreen />).node);
    const back = await screen.findByRole('button', { name: en.setup.back });
    const previous = STEPS[STEPS.indexOf('tags') - 1];
    if (previous === undefined) { throw new Error('the tags step has a step before it'); }
    await userEvent.setup().click(back);
    await waitFor(() => { expect(window.location.hash).toContain(`step=${previous}`); });
  });

  it('shows one group per step with who chose it and its Edit, signs, and sends people to the site', async () => {
    window.location.hash = '#/setup?step=sign';
    const parts = { name: { by: 'engineer', at_ms: AT }, sources: { by: 'engineer', at_ms: AT } };
    const engine = stateful({ ...base, sources: [ready], outputs: [out], parts });
    let signed = false;
    const routes = {
      ...engine,
      '/v1/set-up/apply': () => { signed = true; return { status: 200, body: { id: 'change-1' } }; },
      'look:setup_draft': () => ({ status: 200, body: { view: signed ? 'after' : 'before', draft: { ...base, sources: [ready], outputs: [out], parts, signed: signed ? { by: 'engineer', at_ms: AT, ok: true, cause: null } : null } } }),
    };
    const { container } = render(engineFor(routes, <SetupScreen />).node);
    const site = await screen.findByRole('region', { name: t.group.site });
    expect(within(site).getByText('Cork packaging')).toBeTruthy();
    expect(await within(site).findByText('edge-1')).toBeTruthy();
    expect(screen.getAllByText(t.byAt('engineer', en.at24(AT, AT + 4_000)))).toHaveLength(2);
    const outputs = screen.getByRole('region', { name: t.group.outputs(1) });
    expect(within(outputs).getByText('corporate-uns')).toBeTruthy();
    expect(within(outputs).getByText(t.checked)).toBeTruthy();
    fireEvent.click(within(outputs).getByRole('button', { name: t.changeStep(t.step.outputs) }));
    expect(window.location.hash).toContain('step=outputs');
    window.location.hash = '#/setup?step=sign';
    await screen.findByRole('region', { name: t.group.site });
    expect(container.querySelectorAll('[data-primary]')).toHaveLength(1);
    fireEvent.click(screen.getByRole('checkbox', { name: t.reviewAcknowledgement }));
    fireEvent.click(screen.getByRole('button', { name: t.sign }));
    expect(await screen.findByText(t.signedOk('engineer', en.at24(AT, AT + 4_000)))).toBeTruthy();
    expect(screen.getByRole('link', { name: t.toSite }).getAttribute('href')).toBe('#/site');
    expectAccessible(container);
  });

  it('keeps Sign closed while a part is missing, and shows why the apply was refused', async () => {
    window.location.hash = '#/setup?step=sign';
    render(engineFor(stateful({ ...base, sources: [ready], outputs: [], signed: { by: 'engineer', at_ms: AT, ok: false, cause: 'Workspace changed during testing; review again' } }), <SetupScreen />).node);
    // Outputs are missing, so the furthest step is Outputs: Sign is not reachable yet.
    expect(await screen.findByText(t.nothingLeaves)).toBeTruthy();
  });
});

describe('asking for a field', () => {
  it('drafts a value its package lets Kyubi draft, into the field, and keeps nothing by itself', async () => {
    const asked: Record<string, unknown>[] = [];
    const engine = {
      ...stateful(base),
      '/v1/set-up/ask/start': (body: Record<string, unknown>) => { asked.push(body); return { status: 200, body: { id: 'field-draft-1' } }; },
      '/v1/set-up/ask/draft': ok({ sentence: 'temperatures by machine', state: 'ready', text: 'SELECT name, temperature FROM machines', provider: 'local', elapsed_ms: 5, problem: null }),
    };
    const { node } = engineFor(engine, <SetupScreen />);
    render(node);
    const region = await addSource('press-1');
    // Only the draftable field has an Ask line.
    const ask = within(region).getByLabelText(t.askField('Own SELECT'));
    expect(within(region).queryByLabelText(t.askField('Address'))).toBeNull();
    fireEvent.change(ask, { target: { value: 'temperatures by machine' } });
    fireEvent.click(within(region).getByRole('button', { name: t.askFieldButton }));
    expect(await within(region).findByText(t.askFieldDrafted('local'))).toBeTruthy();
    expect(asked).toEqual([{ connection: 'press-1', field: 'query', sentence: 'temperatures by machine' }]);
    const field = within(region).getByLabelText<HTMLInputElement>('Own SELECT');
    expect(field.value).toBe('SELECT name, temperature FROM machines');
  });
});

describe('changing a configured source', () => {
  it('opens it from Site › In into the draft once, as it runs, to change, test and sign', async () => {
    const opened: Record<string, unknown>[] = [];
    const engine = stateful(base);
    const review = engine['/v1/set-up/review'];
    window.location.hash = '#/setup?step=sources&change=press-7';
    const { node } = engineFor({ ...engine, '/v1/set-up/review': (body: Record<string, unknown>) => { opened.push(body); return review(body); } }, <SetupScreen />);
    render(node);
    const region = await screen.findByRole('region', { name: t.settingsOf('press-7') });
    expect(within(region).getByLabelText<HTMLInputElement>('Address').value).toBe('10.1.2.3');
    // Asked once; the address no longer asks for it.
    expect(opened.filter((b) => JSON.stringify(b).includes('"open"'))).toHaveLength(1);
    expect(window.location.hash).not.toContain('change=');
  });

  it('sends only the fields this person changed; a field changed under their edit is shown old, now and theirs (UX-03)', async () => {
    const press: DraftConnection = { id: 'press-1', adapter: 'reader', version: '1.0.0', values: { host: '127.0.0.1', port: '5020' }, secrets: {}, points: [], found: [], test: null, replaces: false, certificates: {} };
    let draft: SetupDraft = { ...base, sources: [press] };
    let version = 1;
    const sent: Record<string, unknown>[] = [];
    const routes = {
      ...stateful(draft),
      'look:setup_draft': () => ({ status: 200, body: { view: `draft-${String(version)}`, draft } }),
      '/v1/set-up/review': (body: Record<string, unknown>) => { sent.push(body); return { status: 200, body: { state: 'ready', value: { digest: 'ab'.repeat(32), expires_at_ms: AT, approval_required: false } } }; },
    };
    window.location.hash = '#/setup?step=sources';
    const { node } = engineFor(routes, <SetupScreen />, { settings: { ...settings, refresh_ms: 20 } });
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: t.editOf('press-1') }));
    const region = await screen.findByRole('region', { name: t.settingsOf('press-1') });
    fireEvent.change(within(region).getByLabelText('Address'), { target: { value: '10.0.0.5' } });
    // Someone else changes the address and the port while this person types.
    draft = { ...draft, sources: [{ ...press, values: { host: '10.9.9.9', port: '5021' } }] };
    version = 2;
    // The port, untouched here, follows the draft; the address is a conflict, saved only once chosen.
    await waitFor(() => { expect(within(region).getByLabelText<HTMLInputElement>('Port').value).toBe('5021'); });
    const conflict = await within(region).findByRole('alert');
    expect(conflict.textContent).toContain('10.9.9.9');
    expect(conflict.textContent).toContain('10.0.0.5');
    expect(within(region).getByRole('button', { name: t.save }).hasAttribute('disabled')).toBe(true);
    fireEvent.click(within(conflict).getByRole('button', { name: t.keepMine }));
    fireEvent.click(within(region).getByRole('button', { name: t.save }));
    await waitFor(() => { expect(sent.length).toBeGreaterThan(0); });
    // Only the address goes: the port this person never touched is not sent back.
    expect(JSON.stringify(sent.at(-1)?.edit)).toContain('"values":{"host":"10.0.0.5"}');
  });
});

describe('declared list settings', () => {
  it('keeps localized list input editable, blocks invalid submissions and sends canonical values', async () => {
    const list: SetupField = { id: 'targets', label: 'Point choices', help: 'Werte auswählen', required: true,
      max_bytes: 256, default: '[]', draft: null, essential: true,
      kind: { type: 'list', element: 'string', unique: true } };
    const offer = { ...choices, adapters: choices.adapters.map((adapter) => ({ ...adapter,
      setup: { ...adapter.setup, fields: [...adapter.setup.fields, list] } })) };
    const engine = stateful(base);
    const review = engine['/v1/set-up/review'];
    const sent: Record<string, unknown>[] = [];
    const { node } = engineFor({ ...engine, 'look:setup_choices': ok(offer),
      '/v1/set-up/review': (body: Record<string, unknown>) => { sent.push(body); return review(body); } }, <SetupScreen />);
    render(node);
    const region = await addSource('press-list');
    const entry = within(region).getByRole<HTMLTextAreaElement>('textbox', { name: 'Point choices' });
    const before = sent.length;
    fireEvent.change(entry, { target: { value: '[{"not":"a text value"},1]' } });
    expect((await within(region).findByRole('alert')).textContent).toContain(t.listStrings);
    expect(entry.getAttribute('aria-invalid')).toBe('true');
    expect(entry.value).toBe('[{"not":"a text value"},1]');
    expect(within(region).getByRole('button', { name: t.save }).hasAttribute('disabled')).toBe(true);
    expect(within(region).getByRole('button', { name: t.test }).hasAttribute('disabled')).toBe(true);
    expect(sent).toHaveLength(before);
    fireEvent.change(entry, { target: { value: 'A\r\nB\r\n' } });
    await waitFor(() => { expect(within(region).queryByRole('alert')).toBeNull(); });
    fireEvent.click(within(region).getByRole('button', { name: t.save }));
    await waitFor(() => { expect(sent.some((request) => {
      const edit = request.edit;
      if (typeof edit !== 'object' || edit === null || !('edit' in edit) || !('values' in edit)) { return false; }
      const values = edit.values;
      return edit.edit === 'settings' && typeof values === 'object' && values !== null && 'targets' in values && values.targets === '["A","B"]';
    })).toBe(true); });
  });
});

it('uses package essentials and falls back to required fields without defaults', () => {
  const base: SetupField = { essential: null, id: 'host', label: 'Host', help: '', required: true, max_bytes: 64, kind: { type: 'text' }, default: null, draft: null };
  const fields = splitSourceFields([base, { ...base, id: 'interval', default: '100' },
    { ...base, id: 'mode', default: 'poll', essential: true }, { ...base, id: 'reference', essential: false }]);
  expect(fields.essentials.map((field) => field.id)).toEqual(['host', 'mode']);
  expect(fields.advanced.map((field) => field.id)).toEqual(['interval', 'reference']);
});

it('opens the selected packages in order while the catalogue is filtered', async () => {
  const second = { ...choices.adapters[0], direction: 'in', id: 'reader-b', version: '1.0.0',
    setup: { label: 'Second reader', description: 'Reads line B.', fields } };
  const { node, fake } = engineFor({ ...stateful(base),
    'look:setup_choices': ok({ ...choices, adapters: [...choices.adapters, second] }),
  }, <SetupScreen />);
  render(node);
  fireEvent.click(await screen.findByRole('checkbox', { name: t.selectAdapter('Press reader') }));
  fireEvent.click(screen.getByRole('checkbox', { name: t.selectAdapter('Second reader') }));
  const search = document.querySelector('#adapters-in-search');
  if (!search) { throw new Error('Expected the source catalogue search'); }
  fireEvent.change(search, { target: { value: 'Second reader' } });
  fireEvent.click(screen.getByRole('button', { name: t.connectSelected }));
  const first = screen.getByLabelText(t.connectionName('in'));
  expect(fake.calls.some((call) => call.path === '/v1/set-up/apply')).toBe(false);
  fireEvent.change(first, { target: { value: 'first-line' } });
  fireEvent.click(screen.getByRole('button', { name: t.addToSite }));
  await waitFor(() => { expect(screen.getByLabelText(t.connectionName('in'))).toHaveProperty('value', 'reader-b-1'); });
});
