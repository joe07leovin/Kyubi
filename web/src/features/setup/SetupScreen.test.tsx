import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it } from 'vitest';
import type { SetupDraftView } from '../../api/types';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, refuse, type Handler } from '../../test/fakeEngine';
import { AT, sources } from '../../test/samples';
import { SetupScreen } from './SetupScreen';

const t = en.setup;
const empty: SetupDraftView = { view: 'draft-1', draft: { site_name: null, changed: null } };
const named: SetupDraftView = { view: 'draft-2', draft: { site_name: 'Cork packaging', changed: { by: 'engineer', at_ms: AT } } };
const reviewed = ok({ state: 'ready', value: { digest: 'cd'.repeat(32), expires_at_ms: AT, approval_required: false } });

/** The engine's draft, which an applied edit really changes. */
function draftEngine(start: SetupDraftView, extra: Record<string, Handler> = {}) {
  let draft = start;
  return {
    'look:setup_draft': () => ({ status: 200, body: draft }),
    'look:sources': ok(sources),
    '/v1/set-up/review': reviewed,
    '/v1/set-up/apply': () => {
      draft = named;
      return { status: 200, body: { id: 'change-1' } };
    },
    '/v1/jobs/progress': ok({ state: 'complete', result: null }),
    ...extra,
  };
}

function step(name: string) {
  const heading = screen.getByRole('heading', { name, level: 2 });
  const item = heading.closest('li');
  if (item === null) {
    throw new Error(`${name} is not a step`);
  }
  return item;
}

afterEach(() => {
  window.location.hash = '';
});

describe('SetupScreen, the Form', () => {
  it('opens on the name with what is missing, every later step waiting, and nothing kept yet', async () => {
    const { node } = engineFor(draftEngine(empty), <SetupScreen />);
    const { container } = render(node);
    const field = await screen.findByLabelText(t.siteName);
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe(t.title(t.unnamed));
    expect(step(t.step.name).getAttribute('aria-current')).toBe('step');
    expect(step(t.step.schema).textContent).toContain(t.after(t.step.name));
    expect(step(t.step.sign).textContent).toContain(t.after(t.step.outputs));
    expect(screen.getAllByText(t.next(t.missing.name)).length).toBe(2);
    expect(screen.getByText(t.notKept)).toBeTruthy();
    expect(screen.getByText(t.planMissing)).toBeTruthy();
    expect(screen.getByRole('button', { name: t.go(t.step.schema) }).hasAttribute('disabled')).toBe(true);
    expect(field.getAttribute('placeholder')).toBe(t.example);
    expect(await screen.findByText(t.kyubiOn('edge'))).toBeTruthy();
    expectAccessible(container);
  });

  it('keeps a typed name in the engine through review and apply, then goes on to the schema', async () => {
    const { fake, node } = engineFor(draftEngine(empty), <SetupScreen />);
    render(node);
    const field = await screen.findByLabelText(t.siteName);
    fireEvent.change(field, { target: { value: '  Cork packaging ' } });
    expect(screen.getByRole('heading', { level: 1 }).textContent).toBe(t.title('Cork packaging'));
    fireEvent.click(screen.getByRole('button', { name: t.go(t.step.schema) }));
    await waitFor(() => {
      expect(step(t.step.schema).getAttribute('aria-current')).toBe('step');
    });
    expect(fake.calls.find((c) => c.path === '/v1/set-up/review')?.body).toEqual({ resource: 'draft', candidate: { id: 'setup-draft', digest: 'draft-1' }, edit: { edit: 'site_name', name: 'Cork packaging' } });
    expect(fake.calls.find((c) => c.path === '/v1/set-up/apply')?.body).toEqual({ digest: 'cd'.repeat(32), approvals: [] });
    expect(step(t.step.name).textContent).toContain('Cork packaging');
    expect(screen.getByText(en.unavailable)).toBeTruthy();
    expect(screen.getByRole('button', { name: t.go(t.step.sources) }).hasAttribute('disabled')).toBe(true);
    expect(window.location.hash).toContain('step=schema');
  });

  it('after a reload or a restart, opens where the kept draft left off, and Change goes back with the name filled', async () => {
    const { fake, node } = engineFor(draftEngine(named), <SetupScreen />);
    render(node);
    expect(await screen.findByRole('heading', { level: 1, name: t.title('Cork packaging') })).toBeTruthy();
    expect(step(t.step.schema).getAttribute('aria-current')).toBe('step');
    fireEvent.click(within(step(t.step.name)).getByRole('button', { name: t.changeStep(t.step.name) }));
    const field = await screen.findByLabelText(t.siteName);
    expect(field).toHaveProperty('value', 'Cork packaging');
    expect(screen.getByText(t.kept('engineer', en.when(AT, AT + 4_000)))).toBeTruthy();
    // The same name again changes nothing in the engine.
    fireEvent.submit(field);
    await waitFor(() => {
      expect(step(t.step.schema).getAttribute('aria-current')).toBe('step');
    });
    expect(fake.calls.some((c) => c.path === '/v1/set-up/review')).toBe(false);
  });

  it('refuses an edit on a draft someone else changed, says so, and loads the draft again', async () => {
    const { fake, node } = engineFor(draftEngine(empty, { '/v1/set-up/review': refuse(409, 'conflict') }), <SetupScreen />);
    render(node);
    fireEvent.change(await screen.findByLabelText(t.siteName), { target: { value: 'Cork plant' } });
    fireEvent.click(screen.getByRole('button', { name: t.go(t.step.schema) }));
    expect(await screen.findByRole('alert')).toHaveProperty('textContent', t.conflict);
    expect(fake.calls.filter((c) => c.body.operation === 'setup_draft').length).toBeGreaterThan(1);
    expect(step(t.step.name).getAttribute('aria-current')).toBe('step');
  });

  it('shows the engine refusing a name under the field, and an unreachable engine plainly', async () => {
    const { node } = engineFor(draftEngine(empty, { '/v1/set-up/review': refuse(400, 'invalid_request') }), <SetupScreen />);
    render(node);
    const field = await screen.findByLabelText(t.siteName);
    fireEvent.change(field, { target: { value: 'x'.repeat(300) } });
    fireEvent.click(screen.getByRole('button', { name: t.go(t.step.schema) }));
    expect(await screen.findByRole('alert')).toHaveProperty('textContent', t.badName);
    expect(field.getAttribute('aria-invalid')).toBe('true');
    // Typing again clears the old reason.
    fireEvent.change(field, { target: { value: 'Cork' } });
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('shows loading, refused and no-answer states for the draft itself', async () => {
    const refused = engineFor({ 'look:setup_draft': refuse(503, 'unavailable') }, <SetupScreen />);
    const first = render(refused.node);
    expect(await screen.findByText(en.refused.unavailable)).toBeTruthy();
    first.unmount();
    const gone = engineFor({ 'look:setup_draft': () => 'unreachable' }, <SetupScreen />);
    render(gone.node);
    expect(await screen.findByText(en.unreachable.panel)).toBeTruthy();
    expect(screen.queryByLabelText(t.siteName)).toBeNull();
  });

  it('keeps Ask in its place as not available, with Open Form', async () => {
    window.location.hash = '#/setup?mode=ask';
    const { node } = engineFor(draftEngine(empty), <SetupScreen />);
    render(node);
    expect(screen.getByText(t.askMissing)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: t.openForm }));
    expect(await screen.findByLabelText(t.siteName)).toBeTruthy();
  });

  it('can be done by keyboard alone: type, Enter, and the next step opens', async () => {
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
      expect(step(t.step.schema).getAttribute('aria-current')).toBe('step');
    });
  });
});
