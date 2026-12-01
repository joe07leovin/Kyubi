import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it } from 'vitest';
import type { SetupDraftView } from '../../api/types';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, refuse, type Handler } from '../../test/fakeEngine';
import { AT, NOW } from '../../test/samples';
import { SetupScreen } from './SetupScreen';

const t = en.setup;
const empty: SetupDraftView = { view: 'draft-1', draft: { site_name: null, schema: null, site_levels: {}, template: null, stack: [], sources: [], outputs: [], parts: {}, signed: null, changed: null } };
const named: SetupDraftView = { view: 'draft-2', draft: { site_name: 'Cork packaging', schema: null, site_levels: {}, template: null, stack: [], sources: [], outputs: [], parts: {}, signed: null, changed: { by: 'engineer', at_ms: AT } } };
const schemaChosen: SetupDraftView = { view: 'draft-3', draft: { ...named.draft, schema: 'isa95' } };
const choices = { schemas: [
  { id: 'isa95', title: 'ISA-95', line: 'Plant hierarchy', icon: ['M3 3.5h10v3H3z'], recommended: true, machine_types: ['Pump'], levels: ['Enterprise', 'Site', 'Area'], example: 'acme/cork/press-hall', category: 'Standards', in_use: false },
  { id: 'company', title: 'Company', line: 'Our own names', icon: [], recommended: false, machine_types: [], levels: ['Site', 'Line'], example: 'cork/line-1', category: 'Company', in_use: true },
], adapters: [], collector: 'edge-a', templates: [] };
/** The engine's preview of a pack (its real encoder there; a stub of its answer here). */
const preview: Handler = (body) => {
  const pack = choices.schemas.find((c) => c.id === body.pack) ?? choices.schemas[0];
  const levels = Array.isArray(body.levels) ? body.levels : pack?.levels ?? [];
  return { status: 200, body: { pack: pack?.id ?? '', tree: { levels, machine_types: pack?.machine_types ?? [] }, sample: { topic: pack?.example ?? '', payload: JSON.stringify({ schemaVersion: 1, value: 1482, quality: 'good' }) } } };
};
const reviewed = ok({ state: 'ready', value: { digest: 'cd'.repeat(32), expires_at_ms: AT, approval_required: false } });

/** The engine's draft, which an applied edit really changes. */
function draftEngine(start: SetupDraftView, extra: Record<string, Handler> = {}) {
  let draft = start;
  let next = draft;
  return {
    'look:setup_draft': () => ({ status: 200, body: draft }),
    'look:setup_choices': ok(choices),
    'look:schema_preview': preview,
    '/v1/set-up/review': (body: Record<string, unknown>) => {
      if (body.edit && typeof body.edit === 'object' && 'edit' in body.edit && body.edit.edit === 'check_ask_step' && 'step' in body.edit) {
        const step = body.edit.step;
        next = { view: draft.view + '-checked', draft: { ...draft.draft, unchecked_ask: draft.draft.unchecked_ask?.filter((s) => s !== step) ?? [] } };
        return reviewed();
      }
      next = JSON.stringify(body.edit).includes('schema') ? { ...schemaChosen, draft: { ...draft.draft, schema: 'company' } } : { ...named, draft: { ...draft.draft, site_name: 'Cork packaging', changed: named.draft.changed } };
      if (typeof body.ask === 'object' && body.ask !== null && 'id' in body.ask && body.ask.id === 'example-draft') {
        const changed = next.draft.schema !== draft.draft.schema ? 'schema' : 'name';
        next = { ...next, draft: { ...next.draft, unchecked_ask: [...(draft.draft.unchecked_ask ?? []), changed] } };
      }
      return reviewed();
    },
    '/v1/set-up/apply': () => {
      draft = next;
      return { status: 200, body: { id: 'change-1' } };
    },
    '/v1/jobs/progress': ok({ state: 'complete', result: null }),
    ...extra,
  };
}

const list = () => screen.getByRole('navigation', { name: t.steps });
const item = (name: string) => {
  const found = within(list()).getByText(name).closest('li');
  if (found === null) {
    throw new Error(`${name} is not in the step list`);
  }
  return found;
};
const page = () => screen.getByRole('heading', { level: 2 });
/** The step's place, as the page says it: "2 / 6 · Schema". */
const at = (step: keyof typeof t.stepHeading) => t.stepHeading[step];
const go = () => screen.getByRole('button', { name: new RegExp(`^${t.nextTo('')}`) });

afterEach(() => {
  window.location.hash = '';
});

describe('SetupScreen, the schema step', () => {
  it('asks the site once for each level the pack has once per site, and goes on only when a required one is given', async () => {
    const withSite = { ...choices, schemas: choices.schemas.map((c) => (c.id === 'isa95' ? { ...c, site_levels: [{ field: 'enterprise', label: 'Enterprise', required: true }] } : c)) };
    const { fake, node } = engineFor({ ...draftEngine(schemaChosen), 'look:setup_choices': ok(withSite) }, <SetupScreen />);
    window.location.hash = '#/setup?step=schema';
    render(node);
    const field = await screen.findByRole('textbox', { name: /Enterprise/u });
    expect(go()).toHaveProperty('disabled', true);
    fireEvent.change(field, { target: { value: 'Example Group' } });
    expect(go()).toHaveProperty('disabled', false);
    fireEvent.click(go());
    await waitFor(() => {
      expect(fake.calls.some((c) => c.path === '/v1/set-up/review' && JSON.stringify(c.body.edit) === JSON.stringify({ edit: 'site_level', level: 'enterprise', value: 'Example Group' }))).toBe(true);
    });
  });

  it('renames, removes and adds levels, keeps machine types with their measures, and sends them as one change', async () => {
    const { fake, node } = engineFor(draftEngine(schemaChosen, { '/v1/set-up/review': refuse(400, 'invalid_request') }), <SetupScreen />);
    window.location.hash = '#/setup?step=schema';
    const { container } = render(node);
    const levels = await screen.findByRole('list', { name: t.levelsInOrder });
    expect(levels.textContent).toContain('Enterprise');
    // Rename in place: the old name stays beside the new one.
    fireEvent.click(within(levels).getByRole('button', { name: t.renameLevel('Area') }));
    fireEvent.change(within(levels).getByLabelText(t.levelName), { target: { value: 'Process cell' } });
    fireEvent.keyDown(within(levels).getByLabelText(t.levelName), { key: 'Enter' });
    expect(within(levels).getByText(t.was('Area'))).toBeTruthy();
    fireEvent.click(within(levels).getByRole('button', { name: t.removeLevel('Enterprise') }));
    fireEvent.click(within(levels).getByRole('button', { name: t.addLevel }));
    fireEvent.change(within(levels).getByLabelText(t.levelName), { target: { value: 'Equipment' } });
    fireEvent.blur(within(levels).getByLabelText(t.levelName));
    // The engine's preview follows the levels: asked with them, its tree shows them (Preview tab).
    fireEvent.click(screen.getByRole('button', { name: t.schemaTabs.preview }));
    await waitFor(() => {
      expect(screen.getByRole('list', { name: t.structure }).textContent).toContain('Process cell');
    });
    expect(fake.calls.some((c) => c.body.operation === 'schema_preview' && JSON.stringify(c.body.levels) === JSON.stringify(['Site', 'Process cell', 'Equipment']))).toBe(true);
    fireEvent.click(screen.getByRole('button', { name: t.schemaTabs.setup }));
    // No machine types on this step: none is found before a source is connected.
    expect(screen.queryByRole('button', { name: t.addType })).toBeNull();
    expectAccessible(container);
    fireEvent.click(go());
    expect(await screen.findByRole('alert')).toHaveProperty('textContent', t.shapeRefused);
    expect(fake.calls.find((c) => c.path === '/v1/set-up/review')?.body.edit).toEqual({ edit: 'schema_shape', levels: ['Site', 'Process cell', 'Equipment'], machine_types: [{ name: 'Pump', measures: [] }] });
    // Reset goes back to the pack as it is, and the step goes on.
    fireEvent.click(screen.getByRole('button', { name: t.reset }));
    expect(screen.getByRole('list', { name: t.levelsInOrder }).textContent).toContain('Enterprise');
    // The pack's machine kinds stay as meanings in the preview's tree.
    fireEvent.click(screen.getByRole('button', { name: t.schemaTabs.preview }));
    expect(screen.getByRole('list', { name: t.structure }).textContent).toContain('Pump');
  });


  it('uploads the company\'s own schema: a bad file is refused in plain words, a good one is uploaded and chosen', async () => {
    const { fake, node } = engineFor(draftEngine(named, {
      'look:schema_check': (body) => (String(body.text).includes('id =')
        ? { status: 200, body: { id: 'company-lines', problem: null } }
        : { status: 200, body: { id: null, problem: 'The pack has no id: add id = "your-schema" at the top' } }),
    }), <SetupScreen />);
    render(node);
    const picker = await screen.findByLabelText(t.uploadSchema);
    await userEvent.upload(picker, new File(['levels = []'], 'lines.toml', { type: 'text/plain' }));
    expect((await screen.findByRole('alert')).textContent).toContain('The pack has no id');
    expect(fake.calls.some((c) => c.path === '/v1/set-up/review')).toBe(false);
    await userEvent.upload(picker, new File(['id = "company-lines"'], 'lines.toml', { type: 'text/plain' }));
    await waitFor(() => { expect(fake.calls.find((c) => c.path === '/v1/set-up/review')?.body.edit).toEqual({ edit: 'schema_upload', text: 'id = "company-lines"' }); });
  });

  it('offers the schemas Kyubi has with levels and how a value is named, and keeps the choice', async () => {
    const { fake, node, } = engineFor(draftEngine(named), <SetupScreen />);
    const { container } = render(node);
    // Packs as a grid of cards, from their own data (owner 2026-11-23), the recommended one
    // chosen to start with and tagged so; the chips above filter by the packs' own categories.
    const group = await screen.findByRole('list', { name: t.schemaTiles });
    const cards = within(group).getAllByRole('button');
    expect(cards).toHaveLength(2);
    expect(cards[0]?.textContent).toContain('ISA-95');
    expect(cards[0]?.textContent).toContain('Plant hierarchy');
    expect(cards[0]?.getAttribute('aria-pressed')).toBe('true');
    expect(cards[1]?.textContent).toContain('Company');
    expect(within(group).getByText(t.inUse)).toBeTruthy();
    expect(screen.queryByRole('region', { name: en.catalogue.suggested })).toBeNull();
    // No machine types list on the Schema step (owner 2026-11-23).
    expect(container.querySelector('details.machine-types')).toBeNull();
    expect(screen.getByRole('button', { name: en.catalogue.count('Standards', 1) })).toBeTruthy();
    // Its structure as a tree with its machine types, and one sample signal as the engine
    // publishes it: its topic and its message, on the Preview tab.
    fireEvent.click(screen.getByRole('button', { name: t.schemaTabs.preview }));
    expect((await screen.findByRole('list', { name: t.structure })).textContent).toContain('Pump');
    expect(await screen.findByText('acme/cork/press-hall', { selector: '.topic' })).toBeTruthy();
    expect(screen.getByText(/"value": 1482/u)).toBeTruthy();
    expect(fake.calls.some((c) => c.body.operation === 'schema_preview' && c.body.pack === 'isa95' && c.body.levels === null)).toBe(true);
    expect(go().hasAttribute('disabled')).toBe(false);
    expectAccessible(container);
    fireEvent.click(screen.getByRole('button', { name: t.schemaTabs.setup }));
    fireEvent.click(within(screen.getByRole('list', { name: t.schemaTiles })).getByRole('button', { name: /Company/u }));
    // The chosen pack's levels in order and how a value is named.
    expect(screen.getByRole('button', { name: t.renameLevel('Line') })).toBeTruthy();
    expect(screen.getByRole('button', { name: t.removeLevel('Site') })).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: t.schemaTabs.preview }));
    expect(await screen.findByText('cork/line-1', { selector: '.topic' })).toBeTruthy();
    fireEvent.click(go());
    await waitFor(() => {
      expect(page().textContent).toBe(at('sources'));
    });
    expect(fake.calls.find((c) => c.path === '/v1/set-up/review')?.body).toMatchObject({ resource: 'draft', edit: { edit: 'schema', pack: 'company' } });
    expect(within(list()).getByRole('button', { name: t.open(t.step.schema, 'company') })).toBeTruthy();
  });

  it('says plainly when this Kyubi has no schema folder', async () => {
    const { node } = engineFor({ ...draftEngine(named), 'look:setup_choices': ok({ schemas: [], adapters: [], collector: null, templates: [] }) }, <SetupScreen />);
    render(node);
    expect(await screen.findByText(t.noSchemas)).toBeTruthy();
    // The step cannot be passed, and says why.
    expect(screen.getByText(t.noSchemasBlocked)).toBeTruthy();
    expect(go().hasAttribute('disabled')).toBe(true);
    expect(item(t.step.sources).getAttribute('aria-current')).toBeNull();
  });
});

describe('SetupScreen', () => {
  it('opens on the name: the list marks it with what is missing, the right holds only that step', async () => {
    const { node } = engineFor(draftEngine(empty), <SetupScreen />);
    const { container } = render(node);
    const field = await screen.findByLabelText(t.siteName);
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe(t.heading);
    expect(page().textContent).toBe(at('name'));
    expect(item(t.step.name).getAttribute('aria-current')).toBe('step');
    expect(item(t.step.schema).textContent).toBe(`2${t.step.schema}`);
    expect(screen.getByText(t.draftKept)).toBeTruthy();
    expect(go().textContent).toBe(t.nextTo(t.step.schema));
    expect(go().hasAttribute('disabled')).toBe(true);
    expect(screen.queryByRole('button', { name: t.back })).toBeNull();
    expect(screen.getByRole('link', { name: t.closeName }).getAttribute('href')).toBe('#/site');
    expect(field.getAttribute('placeholder')).toBe(t.example);
    expect(container.querySelectorAll('[data-primary]')).toHaveLength(1);
    expectAccessible(container);
  });

  it('keeps a typed name in the engine through review and apply, then the list shows it done', async () => {
    const { fake, node } = engineFor(draftEngine(empty), <SetupScreen />);
    render(node);
    fireEvent.change(await screen.findByLabelText(t.siteName), { target: { value: '  Cork packaging ' } });
    fireEvent.click(go());
    await waitFor(() => {
      expect(page().textContent).toBe(at('schema'));
    });
    expect(fake.calls.find((c) => c.path === '/v1/set-up/review')?.body).toEqual({ resource: 'draft', candidate: { id: 'setup-draft', digest: 'draft-1' }, edit: { edit: 'site_name', name: 'Cork packaging' } });
    expect(fake.calls.find((c) => c.path === '/v1/set-up/apply')?.body).toEqual({ digest: 'cd'.repeat(32), approvals: [] });
    expect(within(list()).getByRole('button', { name: t.open(t.step.name, 'Cork packaging') })).toBeTruthy();
    expect(item(t.step.schema).getAttribute('aria-current')).toBe('step');
    expect(await screen.findByRole('list', { name: t.schemaTiles })).toBeTruthy();
    expect(go().hasAttribute('disabled')).toBe(false);
    expect(window.location.hash).toContain('step=schema');
    // Back returns to the name with it filled in.
    fireEvent.click(screen.getByRole('button', { name: t.back }));
    expect(await screen.findByLabelText(t.siteName)).toHaveProperty('value', 'Cork packaging');
  });

  it('after a reload or a restart, opens where the kept draft left off; the list opens a done step', async () => {
    const { fake, node } = engineFor(draftEngine(named), <SetupScreen />);
    render(node);
    expect(await screen.findByText(t.draftChanged(en.at24(AT, NOW)))).toBeTruthy();
    expect(page().textContent).toBe(at('schema'));
    // Describing the plant is a way to start: not offered again on a later step.
    expect(screen.queryByRole('button', { name: t.siteAsk.title })).toBeNull();
    fireEvent.click(within(list()).getByRole('button', { name: t.open(t.step.name, 'Cork packaging') }));
    const field = await screen.findByLabelText(t.siteName);
    expect(screen.getByRole('button', { name: t.siteAsk.title })).toBeTruthy();
    expect(field).toHaveProperty('value', 'Cork packaging');
    // The same name again changes nothing in the engine.
    fireEvent.submit(field);
    await waitFor(() => {
      expect(page().textContent).toBe(at('schema'));
    });
    expect(fake.calls.some((c) => c.path === '/v1/set-up/review')).toBe(false);
  });

  it('refuses an edit on a draft someone else changed, says so, and loads the draft again', async () => {
    const { fake, node } = engineFor(draftEngine(empty, { '/v1/set-up/review': refuse(409, 'conflict') }), <SetupScreen />);
    render(node);
    fireEvent.change(await screen.findByLabelText(t.siteName), { target: { value: 'Cork plant' } });
    fireEvent.click(go());
    expect(await screen.findByRole('alert')).toHaveProperty('textContent', t.conflict);
    expect(fake.calls.filter((c) => c.body.operation === 'setup_draft').length).toBeGreaterThan(1);
    expect(page().textContent).toBe(at('name'));
  });

  it('shows the engine refusing a name under the field', async () => {
    const { node } = engineFor(draftEngine(empty, { '/v1/set-up/review': refuse(400, 'invalid_request') }), <SetupScreen />);
    render(node);
    const field = await screen.findByLabelText(t.siteName);
    fireEvent.change(field, { target: { value: 'x'.repeat(300) } });
    fireEvent.click(go());
    expect(await screen.findByRole('alert')).toHaveProperty('textContent', t.badName);
    expect(field.getAttribute('aria-invalid')).toBe('true');
    fireEvent.change(field, { target: { value: 'Cork' } });
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('shows refused and no-answer states for the draft itself, never an empty form', async () => {
    const refused = engineFor({ 'look:setup_draft': refuse(503, 'unavailable') }, <SetupScreen />);
    const first = render(refused.node);
    expect(await screen.findByText(en.refused.unavailable)).toBeTruthy();
    first.unmount();
    const gone = engineFor({ 'look:setup_draft': () => 'unreachable' }, <SetupScreen />);
    render(gone.node);
    expect(await screen.findByText(en.unreachable.panel)).toBeTruthy();
    expect(screen.queryByLabelText(t.siteName)).toBeNull();
  });

  it('says each thing once (the box is named in the top bar) and mentions nothing not in this version', async () => {
    const { node } = engineFor(draftEngine(empty), <SetupScreen />);
    render(node);
    await screen.findByLabelText(t.siteName);
    expect(screen.queryByText('edge-a')).toBeNull();
    expect(screen.getByText(t.stepHeading.name).className).toBe('sr-only');
    expect(document.body.textContent).not.toMatch(/not available|in this version/iu);
    expect(screen.getAllByRole('textbox')).toHaveLength(1);
  });

  it('can be done by keyboard alone: type, Enter, and the next step takes the focus', async () => {
    const user = userEvent.setup();
    const { node } = engineFor(draftEngine(empty), <SetupScreen />);
    render(node);
    await screen.findByLabelText(t.siteName);
    await user.click(document.body);
    while (document.activeElement !== screen.getByLabelText(t.siteName)) {
      await user.tab();
    }
    await user.keyboard('Cork packaging{Enter}');
    await waitFor(() => {
      expect(document.activeElement).toBe(page());
    });
    expect(page().textContent).toBe(at('schema'));
  });
});

it('previews a paragraph and marks the filled step until the operator checks it', async () => {
  const sentence = 'Call this site Cork packaging and use our company structure';
  const plan = { name: 'Cork packaging', template: null, schema: 'company', sources: [], outputs: [] };
  const { fake, node } = engineFor(draftEngine(empty, {
    '/v1/set-up/ask/site': ok({ id: 'example-draft' }),
    '/v1/set-up/ask/draft': ok({ sentence, state: 'ready', text: JSON.stringify(plan), provider: 'Example', elapsed_ms: 1, problem: null }),
  }), <SetupScreen />);
  const mounted = render(node);
  fireEvent.click(await screen.findByRole('button', { name: t.siteAsk.title }));
  fireEvent.change(screen.getByRole('textbox', { name: t.siteAsk.title }), { target: { value: sentence } });
  fireEvent.click(screen.getByRole('button', { name: t.siteAsk.draft }));
  const confirm = await screen.findByRole('button', { name: t.siteAsk.apply });
  expect(fake.calls.find((c) => c.path === '/v1/set-up/ask/site')?.body).toEqual({ sentence });
  expect(fake.calls.some((c) => c.path === '/v1/set-up/review')).toBe(false);
  fireEvent.click(confirm);
  await waitFor(() => { expect(fake.calls.some((c) => c.path === '/v1/set-up/review')).toBe(true); });
  // Every edit names the Ask job the engine issued; none says by itself that it is from Ask.
  const reviews = fake.calls.filter((c) => c.path === '/v1/set-up/review' && typeof c.body.edit === 'object' && c.body.edit !== null && 'edit' in c.body.edit && c.body.edit.edit !== 'check_ask_step');
  expect(reviews.length).toBeGreaterThan(0);
  for (const review of reviews) { expect(review.body.ask).toEqual({ id: 'example-draft' }); expect(review.body).not.toHaveProperty('from_ask'); }
  const marked = [t.step.name, t.siteAsk.from].join(' · ');
  expect(await within(list()).findByText(marked)).toBeTruthy();
  expect(screen.getByRole('textbox', { name: t.siteName })).toHaveProperty('value', plan.name);
  const schemaMark = [t.step.schema, t.siteAsk.from].join(' · ');
  expect(await within(list()).findByText(schemaMark)).toBeTruthy();
  mounted.unmount();
  sessionStorage.clear();
  render(node);
  expect(await within(await screen.findByRole('navigation', { name: t.steps })).findByText(marked)).toBeTruthy();
  fireEvent.click(go());
  await waitFor(() => { expect(within(list()).queryByText(marked)).toBeNull(); });
  expect(within(list()).getByText(schemaMark)).toBeTruthy();
});

it.each([['not json'], [JSON.stringify({ name: 7, template: null, schema: null, sources: [], outputs: [] })], [JSON.stringify({ name: null })]])('says an Ask plan Kyubi cannot read in its own words: %s', async (text) => {
  const sentence = 'Call this site Cork packaging';
  const { fake, node } = engineFor(draftEngine(empty, {
    '/v1/set-up/ask/site': ok({ id: 'example-draft' }),
    '/v1/set-up/ask/draft': ok({ sentence, state: 'ready', text, provider: 'Example', elapsed_ms: 1, problem: null }),
  }), <SetupScreen />);
  render(node);
  fireEvent.click(await screen.findByRole('button', { name: t.siteAsk.title }));
  fireEvent.change(screen.getByRole('textbox', { name: t.siteAsk.title }), { target: { value: sentence } });
  fireEvent.click(screen.getByRole('button', { name: t.siteAsk.draft }));
  expect(await screen.findByText(t.siteAsk.invalid)).toBeTruthy();
  expect(screen.queryByText(en.refused.unavailable)).toBeNull();
  expect(screen.queryByRole('button', { name: t.siteAsk.apply })).toBeNull();
  expect(fake.calls.some((c) => c.path === '/v1/set-up/review')).toBe(false);
});
