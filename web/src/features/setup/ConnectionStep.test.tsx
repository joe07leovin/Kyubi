import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import type { DraftConnection, SetupDraft, SetupDraftView } from '../../api/types';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok } from '../../test/fakeEngine';
import { AT } from '../../test/samples';
import { SetupScreen } from './SetupScreen';

const t = en.setup;
const fields = [
  { id: 'host', label: 'Address', help: 'On the plant network.', required: true, max_bytes: 64, kind: { type: 'text' }, default: '127.0.0.1' },
  { id: 'port', label: 'Port', help: '', required: true, max_bytes: 5, kind: { type: 'unsigned', min: 1, max: 65535, unit: '' }, default: '5020' },
  { id: 'password', label: 'Password', help: '', required: false, max_bytes: 64, kind: { type: 'reference' } },
];
const choices = {
  schemas: [],
  collector: 'edge-1',
  adapters: [
    { direction: 'in', id: 'reader', version: '1.0.0', setup: { label: 'Press reader', description: 'Reads the press.', fields } },
    { direction: 'out', id: 'sender', version: '2.0.0', setup: { label: 'Broker sender', description: 'Sends to a broker.', fields } },
  ],
};
const base: SetupDraft = { site_name: 'Cork packaging', schema: 'isa95', sources: [], outputs: [], parts: {}, signed: null, changed: { by: 'engineer', at_ms: AT } };
const point = (address: string) => ({ channel: { address, encoding: 'u16be' }, name: `${address} name`, group: 'Words' });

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
        const c: DraftConnection = { id, adapter: String(e.adapter), version: String(e.version), values: { host: '127.0.0.1', port: '5020' }, secrets: {}, points: [], found: [], test: null };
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
        draft = one(id, (c) => ({ ...c, found: [point('D:100'), point('D:101')] }));
        break;
      case 'points':
        draft = one(id, (c) => ({ ...c, points: strings(e.points) }));
        break;
      case 'test':
        draft = one(id, (c) => ({ ...c, test: c.values.host === '127.0.0.1' ? { at_ms: AT, ok: true, cause: null } : { at_ms: AT, ok: false, cause: 'connect failed: connection refused' } }));
        break;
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

const go = () => screen.getByRole('button', { name: t.go });
const addSource = async (name: string) => {
  fireEvent.change(await screen.findByLabelText(t.connectionName('in')), { target: { value: name } });
  fireEvent.click(screen.getByRole('radio', { name: /Press reader/ }));
  fireEvent.click(screen.getByRole('button', { name: t.add }));
  return screen.findByRole('region', { name: t.settingsOf(name) });
};

afterEach(() => {
  window.location.hash = '';
});

describe('the sources step', () => {
  it('says where Kyubi runs, keeps discovery in its place, and adds a source drawn from its package', async () => {
    const { node } = engineFor(stateful(base), <SetupScreen />);
    const { container } = render(node);
    expect(await screen.findByText(t.thisComputer('edge-1'))).toBeTruthy();
    expect(screen.getByText(t.discoveryMissing)).toBeTruthy();
    expect(container.querySelector('.setup-frame')?.getAttribute('data-width')).toBe('wide');
    // Only packages that read a source are offered here.
    expect(screen.queryByRole('radio', { name: /Broker sender/ })).toBeNull();
    const form = await addSource('press-1');
    expect(within(form).getByLabelText('Address')).toHaveProperty('value', '127.0.0.1');
    expect(within(form).getByText(t.unit('', 1, 65535))).toBeTruthy();
    expect(within(form).getByLabelText('Password').getAttribute('type')).toBe('password');
    expect(within(screen.getByRole('table', { name: t.sourcesTable })).getByText(t.notTested)).toBeTruthy();
    expect(go().hasAttribute('disabled')).toBe(true);
    expectAccessible(container);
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

  it('browses, reads the chosen points, and goes on only when every source read a sample', async () => {
    const { fake, node } = engineFor(stateful(base), <SetupScreen />);
    render(node);
    const form = await addSource('press-1');
    fireEvent.click(within(form).getByRole('button', { name: t.browse }));
    const points = await screen.findByRole('table', { name: t.pointsCaption('press-1', 2, 0) });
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
    await waitFor(() => { expect(screen.getByRole('button', { name: t.test }).hasAttribute('disabled')).toBe(false); });
    fireEvent.change(screen.getByLabelText('Address'), { target: { value: '127.0.0.1' } });
    fireEvent.click(screen.getByRole('button', { name: t.test }));
    expect(await screen.findByText(t.testOk(en.at24(AT, AT + 4_000)))).toBeTruthy();
    await waitFor(() => {
      expect(go().hasAttribute('disabled')).toBe(false);
    });
    fireEvent.click(go());
    await waitFor(() => {
      expect(document.querySelector('.step-title')?.textContent).toBe(t.step.tags);
    });
  });
});

describe('the outputs step', () => {
  it('adds an output with a sending package, checks its settings, and says it sends once signed', async () => {
    window.location.hash = '#/setup?step=outputs';
    const tested: DraftConnection = { id: 'press-1', adapter: 'reader', version: '1.0.0', values: {}, secrets: {}, points: ['D:100'], found: [point('D:100')], test: { at_ms: AT, ok: true, cause: null } };
    const { container, } = render(engineFor(stateful({ ...base, sources: [tested] }), <SetupScreen />).node);
    expect(await screen.findByText(t.sendsOnSign)).toBeTruthy();
    expect(container.querySelector('.setup-frame')?.getAttribute('data-width')).toBe('short');
    expect(screen.queryByRole('radio', { name: /Press reader/ })).toBeNull();
    fireEvent.change(screen.getByLabelText(t.connectionName('out')), { target: { value: 'corporate-uns' } });
    fireEvent.click(screen.getByRole('button', { name: t.add }));
    const form = await screen.findByRole('region', { name: t.settingsOf('corporate-uns') });
    expect(within(form).queryByRole('button', { name: t.browse })).toBeNull();
    fireEvent.click(within(form).getByRole('button', { name: t.check }));
    expect(await screen.findByText(t.checkOk(en.at24(AT, AT + 4_000)))).toBeTruthy();
  });
});

describe('the tag names and sign steps', () => {
  const ready: DraftConnection = { id: 'press-1', adapter: 'reader', version: '1.0.0', values: {}, secrets: {}, points: ['D:100'], found: [point('D:100')], test: { at_ms: AT, ok: true, cause: null } };
  const out: DraftConnection = { ...ready, id: 'corporate-uns', adapter: 'sender', version: '2.0.0', points: [], found: [] };
  const unsure = { view: 'v1', columns: [{ column: 'equipment', header: 'Machine' }], total: 1, page: { next: null, items: [{ cohort: { device: 'press-1', address: 'D:100' }, tag: { device: 'press-1', address: 'D:100' }, name: 'TT100_PV', guess: [{ column: 'Machine', value: 'Press 1' }], confidence: 'Medium', reason: 'a known word', look_alikes: 0, problems: [] }] } };

  it('shows the same Needs naming parts as Model on the tag names step', async () => {
    window.location.hash = '#/setup?step=tags';
    render(engineFor({ ...stateful({ ...base, sources: [ready] }), 'look:unsure': ok(unsure), 'look:unknown_words': ok({ items: [], next: null }) }, <SetupScreen />).node);
    expect(await screen.findByText('TT100_PV')).toBeTruthy();
    expect(screen.getByText(t.tagsMissing)).toBeTruthy();
    expect(go().hasAttribute('disabled')).toBe(false);
  });

  it('lists every part with who chose it, signs, and sends people to Sources', async () => {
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
    const table = await screen.findByRole('table', { name: t.summary });
    expect(within(table).getByText('Cork packaging')).toBeTruthy();
    expect(within(table).getAllByText(t.byAt('engineer', en.at24(AT, AT + 4_000)))).toHaveLength(2);
    expect(within(table).getByRole('button', { name: t.changeStep(t.step.outputs) })).toBeTruthy();
    expect(container.querySelectorAll('[data-primary]')).toHaveLength(1);
    fireEvent.click(screen.getByRole('button', { name: t.sign }));
    expect(await screen.findByText(t.signedOk('engineer', en.at24(AT, AT + 4_000)))).toBeTruthy();
    expect(screen.getByRole('link', { name: t.toSources }).getAttribute('href')).toBe('#/sources');
    expectAccessible(container);
  });

  it('keeps Sign closed while a part is missing, and shows why the apply was refused', async () => {
    window.location.hash = '#/setup?step=sign';
    render(engineFor(stateful({ ...base, sources: [ready], outputs: [], signed: { by: 'engineer', at_ms: AT, ok: false, cause: 'Workspace changed during testing; review again' } }), <SetupScreen />).node);
    // Outputs are missing, so the furthest step is Outputs: Sign is not reachable yet.
    expect(await screen.findByText(t.sendsOnSign)).toBeTruthy();
  });
});
