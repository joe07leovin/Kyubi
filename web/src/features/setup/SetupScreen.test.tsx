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
const empty: SetupDraftView = { view: 'draft-1', draft: { site_name: null, schema: null, sources: [], outputs: [], parts: {}, signed: null, changed: null } };
const named: SetupDraftView = { view: 'draft-2', draft: { site_name: 'Cork packaging', schema: null, sources: [], outputs: [], parts: {}, signed: null, changed: { by: 'engineer', at_ms: AT } } };
const schemaChosen: SetupDraftView = { view: 'draft-3', draft: { ...named.draft, schema: 'isa95' } };
const choices = { schemas: [
  { id: 'isa95', levels: ['Enterprise', 'Site', 'Area'], example: 'acme/cork/press-hall', in_use: false },
  { id: 'company', levels: ['Site', 'Line'], example: 'cork/line-1', in_use: true },
], adapters: [], collector: null };
const reviewed = ok({ state: 'ready', value: { digest: 'cd'.repeat(32), expires_at_ms: AT, approval_required: false } });

/** The engine's draft, which an applied edit really changes. */
function draftEngine(start: SetupDraftView, extra: Record<string, Handler> = {}) {
  let draft = start;
  let next = draft;
  return {
    'look:setup_draft': () => ({ status: 200, body: draft }),
    'look:setup_choices': ok(choices),
    '/v1/set-up/review': (body: Record<string, unknown>) => {
      next = JSON.stringify(body.edit).includes('schema') ? { ...schemaChosen, draft: { ...draft.draft, schema: 'company' } } : { ...named, draft: { ...draft.draft, site_name: 'Cork packaging', changed: named.draft.changed } };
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
const go = () => screen.getByRole('button', { name: t.go });

afterEach(() => {
  window.location.hash = '';
});

describe('SetupScreen, the schema step', () => {
  it('offers the schemas Kyubi has with levels and how a value is named, and keeps the choice', async () => {
    const { fake, node, } = engineFor(draftEngine(named), <SetupScreen />);
    const { container } = render(node);
    const group = await screen.findByRole('group', { name: t.schemas });
    expect(within(group).getAllByRole('radio')).toHaveLength(2);
    expect(within(group).getByText('Enterprise \u203a Site \u203a Area')).toBeTruthy();
    expect(within(group).getByText('acme/cork/press-hall')).toBeTruthy();
    expect(within(group).getByText(t.inUse)).toBeTruthy();
    expect(screen.getByText(t.uploadMissing)).toBeTruthy();
    expect(go().hasAttribute('disabled')).toBe(true);
    expectAccessible(container);
    fireEvent.click(within(group).getByRole('radio', { name: /company/ }));
    fireEvent.click(go());
    await waitFor(() => {
      expect(page().textContent).toBe(t.step.sources);
    });
    expect(fake.calls.find((c) => c.path === '/v1/set-up/review')?.body).toMatchObject({ resource: 'draft', edit: { edit: 'schema', pack: 'company' } });
    expect(within(list()).getByRole('button', { name: t.open(t.step.schema, 'company') })).toBeTruthy();
  });

  it('opens a wide step at full width and a short one as the centred block', async () => {
    const { node } = engineFor(draftEngine(schemaChosen), <SetupScreen />);
    const { container } = render(node);
    await waitFor(() => {
      expect(page().textContent).toBe(t.step.sources);
    });
    expect(container.querySelector('.setup-frame')?.getAttribute('data-width')).toBe('wide');
    fireEvent.click(within(list()).getByRole('button', { name: t.open(t.step.schema, 'isa95') }));
    await waitFor(() => {
      expect(container.querySelector('.setup-frame')?.getAttribute('data-width')).toBe('short');
    });
  });

  it('says plainly when this Kyubi has no schema folder', async () => {
    const { node } = engineFor({ ...draftEngine(named), 'look:setup_choices': ok({ schemas: [], adapters: [], collector: null }) }, <SetupScreen />);
    render(node);
    expect(await screen.findByText(t.noSchemas)).toBeTruthy();
  });
});

describe('SetupScreen', () => {
  it('opens on the name: the list marks it with what is missing, the right holds only that step', async () => {
    const { node } = engineFor(draftEngine(empty), <SetupScreen />);
    const { container } = render(node);
    const field = await screen.findByLabelText(t.siteName);
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe(t.title(t.unnamed));
    expect(page().textContent).toBe(t.step.name);
    expect(item(t.step.name).getAttribute('aria-current')).toBe('step');
    // Each fact once: the missing hint is in the list only.
    expect(screen.getAllByText(t.next(t.missing.name))).toHaveLength(1);
    expect(item(t.step.schema).textContent).toBe(`2${t.step.schema}`);
    expect(screen.getByText(t.notKept)).toBeTruthy();
    expect(go().hasAttribute('disabled')).toBe(true);
    expect(screen.queryByRole('button', { name: t.back })).toBeNull();
    expect(screen.getByRole('link', { name: t.closeName }).getAttribute('href')).toBe('#/');
    expect(field.getAttribute('placeholder')).toBe(t.example);
    expect(container.querySelectorAll('[data-primary]')).toHaveLength(1);
    expectAccessible(container);
  });

  it('keeps a typed name in the engine through review and apply, then the list shows it done', async () => {
    const { fake, node } = engineFor(draftEngine(empty), <SetupScreen />);
    render(node);
    fireEvent.change(await screen.findByLabelText(t.siteName), { target: { value: '  Cork packaging ' } });
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe(t.title('Cork packaging'));
    fireEvent.click(go());
    await waitFor(() => {
      expect(page().textContent).toBe(t.step.schema);
    });
    expect(fake.calls.find((c) => c.path === '/v1/set-up/review')?.body).toEqual({ resource: 'draft', candidate: { id: 'setup-draft', digest: 'draft-1' }, edit: { edit: 'site_name', name: 'Cork packaging' } });
    expect(fake.calls.find((c) => c.path === '/v1/set-up/apply')?.body).toEqual({ digest: 'cd'.repeat(32), approvals: [] });
    expect(within(list()).getByRole('button', { name: t.open(t.step.name, 'Cork packaging') })).toBeTruthy();
    expect(item(t.step.schema).getAttribute('aria-current')).toBe('step');
    expect(await screen.findByRole('group', { name: t.schemas })).toBeTruthy();
    expect(go().hasAttribute('disabled')).toBe(true);
    expect(window.location.hash).toContain('step=schema');
    // Back returns to the name with it filled in.
    fireEvent.click(screen.getByRole('button', { name: t.back }));
    expect(await screen.findByLabelText(t.siteName)).toHaveProperty('value', 'Cork packaging');
  });

  it('after a reload or a restart, opens where the kept draft left off; the list opens a done step', async () => {
    const { fake, node } = engineFor(draftEngine(named), <SetupScreen />);
    render(node);
    expect(await screen.findByRole('heading', { level: 1, name: t.title('Cork packaging') })).toBeTruthy();
    expect(page().textContent).toBe(t.step.schema);
    expect(screen.getByText(t.kept('engineer', en.at24(AT, NOW)))).toBeTruthy();
    fireEvent.click(within(list()).getByRole('button', { name: t.open(t.step.name, 'Cork packaging') }));
    const field = await screen.findByLabelText(t.siteName);
    expect(field).toHaveProperty('value', 'Cork packaging');
    // The same name again changes nothing in the engine.
    fireEvent.submit(field);
    await waitFor(() => {
      expect(page().textContent).toBe(t.step.schema);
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
    expect(page().textContent).toBe(t.step.name);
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

  it('keeps Start from a template and Ask instead at the foot of the list, plainly not available', async () => {
    const { node } = engineFor(draftEngine(empty), <SetupScreen />);
    render(node);
    await screen.findByLabelText(t.siteName);
    fireEvent.click(within(list()).getByRole('button', { name: t.ask }));
    expect(page().textContent).toBe(t.ask);
    expect(screen.getByText(t.askMissing)).toBeTruthy();
    fireEvent.click(within(list()).getByRole('button', { name: t.template }));
    expect(screen.getByText(t.templateMissing)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: t.toForm }));
    expect(await screen.findByLabelText(t.siteName)).toBeTruthy();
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
    expect(page().textContent).toBe(t.step.schema);
  });
});
