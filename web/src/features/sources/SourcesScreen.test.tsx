import { fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, refuse } from '../../test/fakeEngine';
import { AT, NOW, downSource, liveReading, readings, sources, scopedReadings } from '../../test/samples';
import { SourcesScreen } from './SourcesScreen';

const s = en.sources;

describe('SourcesScreen', () => {
  it('shows each source with its state in words and the cause when it is down', async () => {
    const { node } = engineFor({ 'look:sources': ok(sources), 'look:readings': scopedReadings }, <SourcesScreen />);
    const { container } = render(node);
    expect(await screen.findByRole('button', { name: s.expand('press-1') })).toBeTruthy();
    const down = screen.getByRole('button', { name: s.expand('press-2') }).closest('tr');
    expect(down?.className).toBe('row-fault');
    expect(within(down ?? document.body).getByText(s.state.retrying)).toBeTruthy();
    expect(within(down ?? document.body).getByText('connection refused')).toBeTruthy();
    expect(within(down ?? document.body).getByText(s.nextTry(AT, NOW))).toBeTruthy();
    expectAccessible(container);
  });

  it('shows latest readings with meaning, unit, quality, age, and a declared gap as a loss', async () => {
    const { node } = engineFor({ 'look:sources': ok(sources), 'look:readings': scopedReadings }, <SourcesScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: s.expand('press-1') }));
    const row = (await screen.findByText('Plant/Press 1/oil temperature')).closest('tr');
    const inRow = within(row ?? document.body);
    expect(inRow.getByText('41')).toBeTruthy();
    expect(inRow.getByText('degC')).toBeTruthy();
    expect(inRow.getByText('good')).toBeTruthy();
    expect(inRow.getByText(en.age.ago(NOW - AT))).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: s.expand('press-2') }));
    const gap = (await screen.findByText(s.gap('disconnected'))).closest('tr');
    expect(gap?.className).toBe('row-fault');
    expect(within(gap ?? document.body).getByText(s.noMeaning)).toBeTruthy();
    expect(within(gap ?? document.body).getByText(s.gapSince)).toBeTruthy();
  });

  it('never shows an old reading as live: it carries its age and is marked old', async () => {
    const old = { ...readings, page: { next: null, items: [{ ...liveReading, point: 'press-1 p', at_ms: NOW - 3 * 60_000 }] } };
    const { node } = engineFor({ 'look:sources': ok(sources), 'look:readings': ok(old) }, <SourcesScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: s.expand('press-1') }));
    const row = (await screen.findByText(en.age.ago(3 * 60_000))).closest('tr');
    expect(row?.className).toBe('row-none');
    expect(screen.queryByRole('status', { name: s.oldValues })).toBeNull();
    expect(within(row ?? document.body).getByText(en.age.stale)).toBeTruthy();
  });

  it('pages through readings by the engine cursor, one page at a time', async () => {
    const first = { total: 3, not_tracked: 0, page: { items: [liveReading], next: 'c1' } };
    const second = { total: 3, not_tracked: 0, page: { items: [{ ...liveReading, point: 'press-1 second' }], next: null } };
    const { node, fake } = engineFor(
      { 'look:sources': ok(sources), 'look:readings': (b) => ({ status: 200, body: b.after === 'c1' ? second : first }) },
      <SourcesScreen />,
      { settings: { refresh_ms: 60_000, page_items: 1, stale_after_ms: 15_000 } },
    );
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: s.expand('press-1') }));
    await screen.findByText(en.pager.range(1, 1, 3));
    fireEvent.click(screen.getByRole('button', { name: en.pager.next }));
    expect(await screen.findByText('press-1 second')).toBeTruthy();
    expect(screen.getByText(en.pager.range(2, 2, 3))).toBeTruthy();
    expect(screen.queryByText('press-1 D:100')).toBeNull();
    expect(fake.calls.filter((c) => c.body.operation === 'readings').at(-1)?.body).toMatchObject({ after: 'c1', limit: 1 });
    fireEvent.click(screen.getByRole('button', { name: en.pager.previous }));
    expect(await screen.findByText('press-1 D:100')).toBeTruthy();
  });

  it('says how many points are beyond the limit', async () => {
    const { node } = engineFor({ 'look:sources': ok(sources), 'look:readings': ok({ ...readings, not_tracked: 7 }) }, <SourcesScreen />);
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: s.expand('press-1') }));
    expect(await screen.findByText(s.notTracked(7))).toBeTruthy();
  });

  it('says what to do when nothing reports, never a sample number', async () => {
    const empty = { ...sources, sources: [] };
    const none = { total: 0, not_tracked: 0, page: { items: [], next: null } };
    const { node } = engineFor({ 'look:sources': ok(empty), 'look:readings': ok(none) }, <SourcesScreen />);
    render(node);
    expect(await screen.findAllByText(s.empty)).toHaveLength(1);
    expect(screen.queryByRole('region', { name: s.readings })).toBeNull();
  });

  it('shows loading, then a refusal in words', async () => {
    const { node } = engineFor({ 'look:sources': refuse(503, 'unavailable'), 'look:readings': refuse(403, 'forbidden') }, <SourcesScreen />);
    render(node);
    expect(screen.getAllByRole('status').length).toBeGreaterThan(0);
    expect(await screen.findAllByText(en.refused.unavailable)).toHaveLength(2);
  });

  it('shows names that look like markup or commands as plain text, never runs them', async () => {
    const hostile = '<img src=x onerror="alert(1)"> \'; DROP TABLE tags;--';
    const evil = { ...sources, sources: [{ ...downSource, source: hostile, cause: '<script>alert(1)</script>' }] };
    const { node } = engineFor({ 'look:sources': ok(evil), 'look:readings': scopedReadings }, <SourcesScreen />);
    const { container } = render(node);
    expect(await screen.findAllByText(hostile)).toHaveLength(2);
    expect(screen.getAllByText('<script>alert(1)</script>')).toHaveLength(2);
    expect(container.querySelector('img, script')).toBeNull();
  });
  it('keeps readings behind the source row, filters by the exact identity, and preserves future regions', async () => {
    const { node } = engineFor({ 'look:sources': ok(sources), 'look:readings': scopedReadings }, <SourcesScreen />);
    const { container } = render(node);
    const connections = screen.getByRole('region', { name: s.connections });
    await within(connections).findByRole('button', { name: s.expand('press-1') });
    expect(screen.queryByText('Plant/Press 1/oil temperature')).toBeNull();
    fireEvent.click(within(connections).getByRole('button', { name: s.expand('press-1') }));
    expect(await screen.findByText('Plant/Press 1/oil temperature')).toBeTruthy();
    expect(screen.queryByText(s.gap('disconnected'))).toBeNull();
    fireEvent.click(within(connections).getByRole('button', { name: s.expand('press-1') }));
    expect(screen.queryByText('Plant/Press 1/oil temperature')).toBeNull();
    for (const name of [s.tabs.schema, s.tabs.documents, en.r2.missing(1)]) {
      fireEvent.click(screen.getByRole('button', { name }));
      expect(within(screen.getByRole('region', { name })).getByText(en.unavailable)).toBeTruthy();
    }
    expectAccessible(container);
  });

});
