import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import type { ReactNode } from 'react';
import { describe, expect, it } from 'vitest';
import { Client } from '../../api/client';
import { EngineContext } from '../../app/engine';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { fakeEngine, ok, refuse, settings, type Fake, type Handler } from '../../test/fakeEngine';
import { plant, tag, unsure } from '../../test/samples';
import { ModelScreen } from './ModelScreen';

const m = en.model;
const reviewed = ok({ state: 'ready', value: { digest: 'd1', expires_at_ms: 1, approval_required: false } });

function withEngine(routes: Record<string, Handler>, children: ReactNode): { fake: Fake; node: ReactNode } {
  const fake = fakeEngine({ 'look:plant': ok(plant), 'look:unknown_words': ok({ items: [], next: null }), ...routes });
  const engine = { client: new Client('t', fake.fetcher), settings: { ...settings, refresh_ms: 1 }, answered: () => undefined, lost: () => undefined };
  return { fake, node: <EngineContext.Provider value={engine}>{children}</EngineContext.Provider> };
}

describe('ModelScreen', () => {
  it('shows each unsure tag with guess, confidence and reason, and the plant tree', async () => {
    const { node } = withEngine({ 'look:unsure': ok(unsure([tag('TT101_PV')])) }, <ModelScreen />);
    const { container } = render(node);
    expect(await screen.findByText('TT101_PV')).toBeTruthy();
    expect(screen.getByText('Medium')).toBeTruthy();
    expect(screen.getByText('name contains a known machine word')).toBeTruthy();
    expect(await screen.findByText('Plant')).toBeTruthy();
    expect(screen.getByText(m.unmapped(1, 2, 3))).toBeTruthy();
    expect(screen.getByText(m.wordsEmpty)).toBeTruthy();
    expectAccessible(container);
  });

  it('confirms a tag only after asking, through review and apply on the same view', async () => {
    const { fake, node } = withEngine(
      {
        'look:unsure': ok(unsure([tag('TT101_PV')])),
        '/v1/context/review': reviewed,
        '/v1/context/apply': ok({ id: 'change-1' }),
        '/v1/jobs/progress': ok({ state: 'complete', result: null }),
      },
      <ModelScreen />,
    );
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: m.confirm }));
    expect(fake.calls.some((c) => c.path === '/v1/context/review')).toBe(false);
    const dialog = screen.getByRole('dialog', { name: m.sureTitle('TT101_PV') });
    fireEvent.click(dialog.querySelector('.btn') ?? dialog);
    expect(await screen.findByRole('status', { name: m.done })).toBeTruthy();
    const review = fake.calls.find((c) => c.path === '/v1/context/review');
    expect(review?.body).toMatchObject({ candidate: { digest: 'view-1' }, edit: { edit: 'confirm' } });
  });

  it('says plainly when the mapping changed since the view was opened', async () => {
    const { node } = withEngine({ 'look:unsure': ok(unsure([tag('TT101_PV')])), '/v1/context/review': refuse(409, 'conflict') }, <ModelScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: m.confirm }));
    const dialog = screen.getByRole('dialog');
    fireEvent.click(dialog.querySelector('.btn') ?? dialog);
    expect(await screen.findByRole('alert', { name: en.refused.conflict })).toBeTruthy();
  });

  it('will not confirm a tag the check would refuse, and offers to correct it', async () => {
    const { fake, node } = withEngine(
      {
        'look:unsure': ok(unsure([tag('TT9', { problems: ['`area`: required value is empty'] })])),
        '/v1/context/review': reviewed,
        '/v1/context/apply': ok({ id: 'change-1' }),
        '/v1/jobs/progress': ok({ state: 'complete', result: null }),
      },
      <ModelScreen />,
    );
    render(node);
    expect((await screen.findByRole('button', { name: m.confirm })).hasAttribute('disabled')).toBe(true);
    expect(screen.getByText('`area`: required value is empty')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: m.correct }));
    fireEvent.change(screen.getByLabelText('Machine'), { target: { value: 'Press 2' } });
    fireEvent.click(screen.getByRole('button', { name: m.saveCorrection }));
    const dialog = screen.getByRole('dialog');
    fireEvent.click(dialog.querySelector('.btn') ?? dialog);
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body).toMatchObject({
        edit: { edit: 'correct', cells: { equipment: 'Press 2' } },
      });
    });
  });

  it('confirms look-alikes together in one change', async () => {
    const { fake, node } = withEngine(
      {
        'look:unsure': ok(unsure([tag('TT101_PV', { look_alikes: 4 })])),
        '/v1/context/review': reviewed,
        '/v1/context/apply': ok({ id: 'change-1' }),
        '/v1/jobs/progress': ok({ state: 'complete', result: null }),
      },
      <ModelScreen />,
    );
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: m.confirmAlike(4) }));
    const dialog = screen.getByRole('dialog', { name: m.sureAlike('TT101_PV', 4) });
    fireEvent.click(dialog.querySelector('.btn') ?? dialog);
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
});
