import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok } from '../../test/fakeEngine';
import { AT, learningSample } from '../../test/samples';
import { LearningScreen } from './LearningScreen';
import { TeachScreen } from './TeachScreen';

const t = en.learning;
const reviewed = ok({ state: 'ready', value: { digest: 'cd'.repeat(32), expires_at_ms: AT, approval_required: false } });
const engine = (view = learningSample) => ({
  'look:learning': ok(view),
  '/v1/learning/review': reviewed,
  '/v1/learning/apply': ok({ id: 'change-1' }),
  '/v1/jobs/progress': ok({ state: 'complete', result: null }),
});

afterEach(() => {
  window.location.hash = '';
});

describe('Learning', () => {
  it('lists what is learned with its state and shows the picked range per operating state', async () => {
    const { node } = engineFor(engine(), <LearningScreen />);
    const { container } = render(node);
    expect(await screen.findByRole('heading', { level: 2, name: 'Drive behaviour' })).toBeTruthy();
    const list = screen.getByRole('list', { name: t.list });
    expect(within(list).getAllByRole('button')).toHaveLength(3);
    expect(within(list).getByRole('button', { name: /Energy per machine/u }).textContent).toContain(t.states.waiting);
    expect(within(list).getByRole('button', { name: /Drive behaviour/u }).textContent).toContain(t.states.use);
    const detail = screen.getByRole('region', { name: 'Drive behaviour' });
    expect(list.textContent).toContain(t.outsideCount(3));
    expect(detail.textContent).toContain('Running');
    expect(detail.textContent).toContain(t.meanSpread(49.9, 0.2));
    expect(detail.textContent).toContain(t.band(49.1, 52) + ' Hz');
    expect(within(detail).getByRole('region', { name: t.outsideTitle }).textContent).toContain('52 Hz');
    // A range is not trained by a person: no Train for it.
    expect(within(detail).queryByRole('button', { name: t.train })).toBeNull();
    expect(screen.getByRole('link', { name: t.teach }).getAttribute('href')).toBe('#/learning/teach');
    expectAccessible(container);
  });

  it('reviews a classification against the displayed reading and pack', async () => {
    const { fake, node } = engineFor(engine(), <LearningScreen />);
    render(node);
    const row = await screen.findByRole('region', { name: t.outsideTitle });
    expect(row.textContent).toContain('Drive 1');
    expect(row.textContent).toContain(t.band(49.1, 50.8) + ' Hz');
    // The time in the screens' one format; the reading in figures with its unit; the two answers stand apart.
    const time = row.querySelector('time');
    expect(time?.textContent).toBe(en.shortWhen(Date.parse(time?.dateTime ?? '')));
    expect(row.querySelector('.reading-unit .figure')).not.toBeNull();
    // The previous range like the reading: figures in the figure class, the unit quiet beside them.
    const previous = within(row).getByText(t.band(49.1, 50.8), { selector: '.figure' });
    expect(previous.closest('.reading-unit')?.querySelector('small')?.textContent).toBe('Hz');
    expect(within(row).getByRole('button', { name: t.noFault }).closest('.answer-acts')).not.toBeNull();
    fireEvent.click(within(row).getByRole('button', { name: t.noFault }));
    expect(await within(row).findByText(t.answerSaved)).toBeTruthy();
    expect(fake.calls.find((call) => call.path === '/v1/learning/review')?.body).toEqual({
      resource: 'pack', candidate: { id: 'drive-behaviour', digest: 'learning-1' },
      change: { change: 'answer', seq: 1, fault: false },
    });
  });

  it('draws the relation and writes its fit', async () => {
    window.location.hash = '#/learning?pack=pump-curve';
    const { node } = engineFor(engine(), <LearningScreen />);
    render(node);
    const detail = await screen.findByRole('region', { name: 'Pump curve' });
    expect(detail.textContent).toContain(t.fitLine(1, 2, 0.02, 'speed', 'flow'));
    expect(detail.textContent).toContain(t.explainsOf(0.98));
    expect(within(detail).getByRole('img', { name: t.chart('speed', 'flow') })).toBeTruthy();
    expect(detail.querySelectorAll('circle')).toHaveLength(3);
  });

  it('shows a model’s versions with who decided, and trains the next one through a reviewed change', async () => {
    window.location.hash = '#/learning?pack=energy-per-machine';
    const { fake, node } = engineFor(engine(), <LearningScreen />);
    render(node);
    const detail = await screen.findByRole('region', { name: 'Energy per machine' });
    expect(detail.textContent).toContain(t.versionState(null));
    expect(within(detail).getByRole('link', { name: t.inDecisions }).getAttribute('href')).toBe('#/decisions?filter=learning');
    expect(detail.textContent).toContain('approved by j.engineer');
    fireEvent.click(within(detail).getByRole('button', { name: t.train }));
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/learning/review')?.body).toEqual({ resource: 'pack', candidate: { id: 'energy-per-machine', digest: 'learning-1' }, change: { change: 'train' } });
    });
    expect(await screen.findByText(t.trained)).toBeTruthy();
  });

  it('says plainly when nothing is learned', async () => {
    const { node } = engineFor(engine({ view: 'empty', packs: [] }), <LearningScreen />);
    render(node);
    expect(await screen.findByText(t.none)).toBeTruthy();
  });
});

describe('Teach', () => {
  it('lists the packs on this box and keeps the ways not in this version, marked so', async () => {
    const { node } = engineFor(engine(), <TeachScreen />);
    const { container } = render(node);
    const packs = await screen.findByRole('list', { name: en.teach.packList });
    expect(within(packs).getAllByRole('button')).toHaveLength(3);
    // Only what Kyubi has (owner 2026-11-22): no region for asking, templates or your own model.
    expect(screen.queryByRole('region', { name: en.teach.ask })).toBeNull();
    expect(screen.queryByRole('region', { name: en.teach.own })).toBeNull();
    expect(document.body.textContent).not.toMatch(/not available|in this version/iu);
    fireEvent.click(within(packs).getByRole('button', { name: /Pump curve/u }));
    expect(window.location.hash).toBe('#/learning?pack=pump-curve');
    expectAccessible(container);
  });
});
