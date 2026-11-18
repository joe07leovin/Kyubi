import { fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, refuse } from '../../test/fakeEngine';
import { AT, NOW, downSource, liveReading, readings, sources } from '../../test/samples';
import { SourcesScreen } from './SourcesScreen';

const s = en.sources;

describe('SourcesScreen', () => {
  it('shows each source with its state in words and the cause when it is down', async () => {
    const { node } = engineFor({ 'look:sources': ok(sources), 'look:readings': ok(readings) }, <SourcesScreen />);
    const { container } = render(node);
    expect(await screen.findByText(s.state.up)).toBeTruthy();
    const down = screen.getByText('press-2').closest('tr');
    expect(down?.className).toBe('row-fault');
    expect(within(down ?? document.body).getByText(s.state.retrying)).toBeTruthy();
    expect(within(down ?? document.body).getByText('connection refused')).toBeTruthy();
    expect(within(down ?? document.body).getByText(s.nextTry(AT, NOW))).toBeTruthy();
    expectAccessible(container);
  });

  it('shows latest readings with meaning, unit, quality, age, and a declared gap as a loss', async () => {
    const { node } = engineFor({ 'look:sources': ok(sources), 'look:readings': ok(readings) }, <SourcesScreen />);
    render(node);
    const row = (await screen.findByText('Plant/Press 1/oil temperature')).closest('tr');
    const inRow = within(row ?? document.body);
    expect(inRow.getByText('41')).toBeTruthy();
    expect(inRow.getByText('degC')).toBeTruthy();
    expect(inRow.getByText('good')).toBeTruthy();
    expect(inRow.getByText(en.age.ago(NOW - AT))).toBeTruthy();
    const gap = screen.getByText(s.gap('disconnected')).closest('tr');
    expect(gap?.className).toBe('row-fault');
    expect(within(gap ?? document.body).getByText(s.noMeaning)).toBeTruthy();
    expect(within(gap ?? document.body).getByText(s.gapSince)).toBeTruthy();
  });

  it('never shows an old reading as live: it carries its age and is marked old', async () => {
    const old = { ...readings, page: { next: null, items: [{ ...liveReading, point: 'p', at_ms: NOW - 3 * 60_000 }] } };
    const { node } = engineFor({ 'look:sources': ok(sources), 'look:readings': ok(old) }, <SourcesScreen />);
    render(node);
    const row = (await screen.findByText(en.age.ago(3 * 60_000))).closest('tr');
    expect(row?.className).toBe('row-warn');
    expect(within(row ?? document.body).getByText(en.age.stale)).toBeTruthy();
  });

  it('pages through readings by the engine cursor, one page at a time', async () => {
    const first = { total: 3, not_tracked: 0, page: { items: [liveReading], next: 'c1' } };
    const second = { total: 3, not_tracked: 0, page: { items: [{ ...liveReading, point: 'second' }], next: null } };
    const { node, fake } = engineFor(
      { 'look:sources': ok(sources), 'look:readings': (b) => ({ status: 200, body: b.after === 'c1' ? second : first }) },
      <SourcesScreen />,
      { settings: { refresh_ms: 60_000, page_items: 1, stale_after_ms: 15_000 } },
    );
    render(node);
    await screen.findByText(en.pager.range(1, 1, 3));
    fireEvent.click(screen.getByRole('button', { name: en.pager.next }));
    expect(await screen.findByText('second')).toBeTruthy();
    expect(screen.getByText(en.pager.range(2, 2, 3))).toBeTruthy();
    expect(screen.queryByText('press-1 D:100')).toBeNull();
    expect(fake.calls.filter((c) => c.body.operation === 'readings').at(-1)?.body).toMatchObject({ after: 'c1', limit: 1 });
    fireEvent.click(screen.getByRole('button', { name: en.pager.previous }));
    expect(await screen.findByText('press-1 D:100')).toBeTruthy();
  });

  it('says how many points are beyond the limit', async () => {
    const { node } = engineFor({ 'look:sources': ok(sources), 'look:readings': ok({ ...readings, not_tracked: 7 }) }, <SourcesScreen />);
    render(node);
    expect(await screen.findByText(s.notTracked(7))).toBeTruthy();
  });

  it('says what to do when nothing reports, never a sample number', async () => {
    const empty = { ...sources, sources: [] };
    const none = { total: 0, not_tracked: 0, page: { items: [], next: null } };
    const { node } = engineFor({ 'look:sources': ok(empty), 'look:readings': ok(none) }, <SourcesScreen />);
    render(node);
    expect(await screen.findByText(s.empty)).toBeTruthy();
    expect(await screen.findByText(s.readingsEmpty)).toBeTruthy();
  });

  it('shows loading, then a refusal in words', async () => {
    const { node } = engineFor({ 'look:sources': refuse(503, 'unavailable'), 'look:readings': refuse(403, 'forbidden') }, <SourcesScreen />);
    render(node);
    expect(screen.getAllByRole('status').length).toBeGreaterThan(0);
    expect(await screen.findByText(en.refused.unavailable)).toBeTruthy();
    expect(await screen.findByText(en.refused.forbidden)).toBeTruthy();
  });

  it('shows names that look like markup or commands as plain text, never runs them', async () => {
    const hostile = '<img src=x onerror="alert(1)"> \'; DROP TABLE tags;--';
    const evil = { ...sources, sources: [{ ...downSource, source: hostile, cause: '<script>alert(1)</script>' }] };
    const { node } = engineFor({ 'look:sources': ok(evil), 'look:readings': ok(readings) }, <SourcesScreen />);
    const { container } = render(node);
    expect(await screen.findByText(hostile)).toBeTruthy();
    expect(screen.getByText('<script>alert(1)</script>')).toBeTruthy();
    expect(container.querySelector('img, script')).toBeNull();
  });
});
