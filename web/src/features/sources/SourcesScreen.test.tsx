import { render, screen } from '@testing-library/react';
import type { ReactNode } from 'react';
import { describe, expect, it } from 'vitest';
import { Client } from '../../api/client';
import { EngineContext } from '../../app/engine';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { fakeEngine, ok, refuse, settings, type Handler } from '../../test/fakeEngine';
import { readings, sources } from '../../test/samples';
import { SourcesScreen } from './SourcesScreen';

function withEngine(routes: Record<string, Handler>, children: ReactNode) {
  const fake = fakeEngine(routes);
  const engine = { client: new Client('t', fake.fetcher), settings, answered: () => undefined, lost: () => undefined };
  return <EngineContext.Provider value={engine}>{children}</EngineContext.Provider>;
}

describe('SourcesScreen', () => {
  it('shows each source with its state in words and the cause when it is down', async () => {
    const { container } = render(withEngine({ 'look:sources': ok(sources), 'look:readings': ok(readings) }, <SourcesScreen />));
    expect(await screen.findByText(en.sources.state.up)).toBeTruthy();
    expect(screen.getByText(en.sources.state.retrying)).toBeTruthy();
    expect(screen.getByText('connection refused')).toBeTruthy();
    expectAccessible(container);
  });
  it('shows latest readings with meaning, unit, quality, and a declared gap', async () => {
    render(withEngine({ 'look:sources': ok(sources), 'look:readings': ok(readings) }, <SourcesScreen />));
    expect(await screen.findByText('Plant/Press 1/oil temperature')).toBeTruthy();
    expect(screen.getByText(en.sources.value('41', 'degC'))).toBeTruthy();
    expect(screen.getByText('good')).toBeTruthy();
    expect(screen.getByText(en.sources.noMeaning)).toBeTruthy();
    expect(screen.getByText(en.sources.gap('disconnected', readings.page.items[1]?.gap?.last_seen_ms ?? 0))).toBeTruthy();
  });
  it('says what to do when nothing reports, never a sample number', async () => {
    const empty = { ...sources, sources: [] };
    const none = { total: 0, not_tracked: 0, page: { items: [], next: null } };
    render(withEngine({ 'look:sources': ok(empty), 'look:readings': ok(none) }, <SourcesScreen />));
    expect(await screen.findByText(en.sources.empty)).toBeTruthy();
    expect(await screen.findByText(en.sources.readingsEmpty)).toBeTruthy();
  });
  it('shows loading, then a refusal in words', async () => {
    render(withEngine({ 'look:sources': refuse(503, 'unavailable'), 'look:readings': refuse(403, 'forbidden') }, <SourcesScreen />));
    expect(screen.getAllByRole('status').length).toBeGreaterThan(0);
    expect(await screen.findByText(en.refused.unavailable)).toBeTruthy();
    expect(await screen.findByText(en.refused.forbidden)).toBeTruthy();
  });
});
