import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import type { ReactNode } from 'react';
import { describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, settings, type Handler } from '../../test/fakeEngine';
import { plant, tag, unsure } from '../../test/samples';
import { ModelScreen } from './ModelScreen';

const m = en.model;
const reviewed = ok({ state: 'ready', value: { digest: 'd1', expires_at_ms: 1, approval_required: false } });
const applied = { '/v1/context/review': reviewed, '/v1/context/apply': ok({ id: 'change-1' }), '/v1/jobs/progress': ok({ state: 'complete', result: null }) };

function withEngine(routes: Record<string, Handler>, children: ReactNode) {
  return engineFor({ 'look:plant': ok(plant), 'look:unknown_words': ok({ items: [], next: null }), ...routes }, children, {
    settings: { ...settings, refresh_ms: 20 },
  });
}

function confirmInDialog() {
  const dialog = screen.getByRole('dialog');
  fireEvent.click(within(dialog).getByRole('button', { name: m.confirm }));
}

describe('ModelScreen', () => {
  it('shows each unsure tag with guess, confidence and reason, and the plant tree', async () => {
    const { node } = withEngine({ 'look:unsure': ok(unsure([tag('TT101_PV')])) }, <ModelScreen />);
    const { container } = render(node);
    expect(await screen.findByText('TT101_PV')).toBeTruthy();
    expect(screen.getByText('Medium')).toBeTruthy();
    expect(screen.getByText('name contains a known machine word')).toBeTruthy();
    expect(await screen.findByText(m.unmapped(1, 2, 3))).toBeTruthy();
    expect(screen.getAllByText('Plant')).toHaveLength(2);
    expect(screen.getByText(m.wordsEmpty)).toBeTruthy();
    expectAccessible(container);
  });

  it('asks for the plant top level once, not once for the summary and again for the tree', async () => {
    const { node, fake } = withEngine({ 'look:unsure': ok(unsure([])) }, <ModelScreen />);
    render(node);
    await screen.findByText(m.unmapped(1, 2, 3));
    const tops = fake.calls.filter((c) => c.body.operation === 'plant' && c.body.parent === null);
    expect(tops).toHaveLength(1);
  });

  it('confirms a tag only after asking, through review and apply on the same view, then says so', async () => {
    const { fake, node } = withEngine({ 'look:unsure': ok(unsure([tag('TT101_PV')])), ...applied }, <ModelScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: m.confirm }));
    expect(fake.calls.some((c) => c.path === '/v1/context/review')).toBe(false);
    expect(screen.getByRole('dialog', { name: m.sureTitle('TT101_PV') })).toBeTruthy();
    confirmInDialog();
    const done = await screen.findByRole('status', { name: m.done });
    await waitFor(() => {
      expect(document.activeElement).toBe(done.parentElement);
    });
    const review = fake.calls.find((c) => c.path === '/v1/context/review');
    expect(review?.body).toMatchObject({ candidate: { digest: 'view-1' }, edit: { edit: 'confirm' } });
  });

  it('on a stale view shows the reason and loads the list again', async () => {
    let view = 'view-1';
    const { fake, node } = withEngine(
      {
        'look:unsure': () => ({ status: 200, body: { ...unsure([tag('TT101_PV')]), view } }),
        '/v1/context/review': () => {
          view = 'view-2';
          return { status: 409, body: { error: 'conflict', message: 'conflict' } };
        },
      },
      <ModelScreen />,
    );
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: m.confirm }));
    confirmInDialog();
    expect(await screen.findByRole('alert', { name: en.refused.conflict })).toBeTruthy();
    const asked = fake.calls.filter((c) => c.body.operation === 'unsure').length;
    await waitFor(() => {
      expect(fake.calls.filter((c) => c.body.operation === 'unsure').length).toBeGreaterThan(asked);
    });
    fireEvent.click(screen.getByRole('button', { name: m.confirm }));
    confirmInDialog();
    await waitFor(() => {
      expect(fake.calls.filter((c) => c.path === '/v1/context/review').at(-1)?.body).toMatchObject({ candidate: { digest: 'view-2' } });
    });
  });

  it('offers only Correct for a tag the check would refuse, and sends the correction', async () => {
    const { fake, node } = withEngine({ 'look:unsure': ok(unsure([tag('TT9', { problems: ['`area`: required value is empty'], look_alikes: 3 })])), ...applied }, <ModelScreen />);
    render(node);
    const card = await screen.findByRole('article', { name: 'TT9' });
    expect(within(card).queryByRole('button', { name: m.confirm })).toBeNull();
    expect(within(card).queryByRole('button', { name: m.confirmAlike(3) })).toBeNull();
    expect(within(card).getByText('`area`: required value is empty')).toBeTruthy();
    fireEvent.click(within(card).getByRole('button', { name: m.correct }));
    const field = screen.getByLabelText('Machine');
    expect(document.activeElement).toBe(field);
    fireEvent.change(field, { target: { value: 'Press 2' } });
    fireEvent.click(screen.getByRole('button', { name: m.saveCorrection }));
    confirmInDialog();
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body).toMatchObject({
        edit: { edit: 'correct', cells: { equipment: 'Press 2' } },
      });
    });
  });

  it('confirms look-alikes together in one change', async () => {
    const { fake, node } = withEngine({ 'look:unsure': ok(unsure([tag('TT101_PV', { look_alikes: 4 })])), ...applied }, <ModelScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: m.confirmAlike(4) }));
    expect(screen.getByRole('dialog', { name: m.sureAlike('TT101_PV', 4) })).toBeTruthy();
    confirmInDialog();
    await waitFor(() => {
      expect(fake.calls.filter((c) => c.path === '/v1/context/review')).toHaveLength(1);
    });
    expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body).toMatchObject({ edit: { edit: 'confirm_look_alikes' } });
  });

  it('says when every tag is sure', async () => {
    const { node } = withEngine({ 'look:unsure': ok(unsure([])) }, <ModelScreen />);
    render(node);
    expect(await screen.findByText(m.unsureEmpty)).toBeTruthy();
  });

  it('opens the plant tree level by level with the same part', async () => {
    const top = { ...plant, page: { next: null, items: [{ id: 'n1', level: 'site', label: 'Plant', class: null, children: 1 }] } };
    const child = { ...plant, page: { next: 'more', items: [{ id: 'n2', level: 'machine', label: 'Press 1', class: 'press', children: 0 }] } };
    const { node } = withEngine({ 'look:unsure': ok(unsure([])), 'look:plant': (b) => ({ status: 200, body: b.parent === 'n1' ? child : top }) }, <ModelScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: m.open('Plant') }));
    expect(await screen.findByText('Press 1')).toBeTruthy();
    expect(screen.getByText(en.list(['machine', 'press']))).toBeTruthy();
    expect(screen.getByText(m.treeMore)).toBeTruthy();
  });
});
