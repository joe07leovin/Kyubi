import contract from '../../api/contract.json';
import { fireEvent, render, screen } from '@testing-library/react';
import type { ReactNode } from 'react';
import { beforeEach, describe, expect, it } from 'vitest';
import { en } from '../../strings/en';
import { engineFor, ok, settings, type Handler } from '../../test/fakeEngine';
import { plant, unsure, machineMeasures, machines, sources } from '../../test/samples';
import { ModelScreen } from './ModelScreen';

const m = en.model;
function withEngine(routes: Record<string, Handler>, children: ReactNode) {
  return engineFor({ 'look:plant': ok(plant), 'look:machines': ok(machines), 'look:sources': ok(sources), 'look:measures': ok(machineMeasures), 'look:unknown_words': ok({ items: [], next: null }), ...routes }, children, {
    settings: { ...settings, refresh_ms: 60_000 },
  });
}

describe('ModelScreen', () => {
  beforeEach(() => { window.location.hash = '#/model'; });

  it('asks for the plant top level once, not once for the summary and again for the tree', async () => {
    const { node, fake } = withEngine({ 'look:unsure': ok(unsure([])) }, <ModelScreen />);
    render(node);
    await screen.findByText(en.r3.machines(1, 1));
    const tops = fake.calls.filter((c) => c.body.operation === 'machines');
    expect(tops).toHaveLength(1);
  });






  it('shows schema-owned machines under place headings, never signal leaves', async () => {
    const { node } = withEngine({ 'look:unsure': ok(unsure([])) }, <ModelScreen />);
    render(node);
    expect(await screen.findByText('Packaging hall')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: m.select('Press 1') }));
    expect(await screen.findByText('oil temperature')).toBeTruthy();
    expect(screen.queryByRole('button', { name: m.select('oil temperature') })).toBeNull();
    expect(screen.getByText('press must have temperature')).toBeTruthy();
    expect(screen.getByText(en.r3.typeFrom('press', 'Packaging hall', 'company-schema'))).toBeTruthy();
  });








  it('links the waiting count to Site Tags and removes the Names tab', async () => {
    window.location.hash = '#/model';
    render(withEngine({ 'look:tag_pattern': ok(contract.tag_pattern) }, <ModelScreen />).node);
    expect((await screen.findByRole('link', { name: en.tags.waiting(contract.tag_pattern.waiting) })).getAttribute('href')).toBe('#/site?tab=tags');
    expect(screen.queryByRole('button', { name: /^Names/u })).toBeNull();
  });

  it('lists a machine a drawing declared with how it is known, by the engine\'s code', async () => {
    const [mapped] = machines.page.items;
    if (mapped === undefined) { throw new Error('the sample holds a machine'); }
    const declared = { ...mapped, node: { ...mapped.node, id: 'm2', label: 't-302', measures: 0, children: 0 }, place: 'filter-hall', kind: null, requirements: [], sources: [], presence: 'declared_only' as const };
    const loose = { ...mapped, node: { ...mapped.node, id: 'm3', label: 'Press 2' }, presence: 'undeclared' as const };
    const { node } = withEngine({ 'look:unsure': ok(unsure([])), 'look:machines': ok({ ...machines, total: 3, places: 2, page: { items: [mapped, declared, loose], next: null } }) }, <ModelScreen />);
    render(node);
    const row = (name: string) => screen.findByRole('button', { name: m.select(name) });
    expect((await row('t-302')).textContent).toContain(m.presence.declared_only());
    expect((await row('t-302')).textContent).not.toContain(en.r2.measures(0));
    expect((await row('Press 1')).textContent).toContain(en.r2.measures(1));
    expect((await row('Press 1')).textContent).not.toContain(m.presence.undeclared(''));
    expect((await row('Press 2')).textContent).toContain(m.presence.undeclared(en.r2.measures(1)));
    expect(screen.getByText('filter-hall')).toBeTruthy();
  });

  it('keeps Plant, Ontology and drawing regions, and shows no invented binding', async () => {
    const child = { ...plant, page: { next: null, items: [{ measures: 1, id: 'm1', level: null, label: 'oil temperature', class: null, children: 0 }] } };
    const { node } = withEngine({ 'look:unsure': ok(unsure([])), 'look:plant': (body) => ({ status: 200, body: body.parent === null ? plant : child }) }, <ModelScreen />);
    render(node);
    expect(screen.getByRole('button', { name: m.tabs.plant }).getAttribute('aria-pressed')).toBe('true');
    fireEvent.click(await screen.findByRole('button', { name: m.select('Press 1') }));
    expect(await screen.findByText('oil temperature')).toBeTruthy();
    expect(screen.getByText('D:100')).toBeTruthy();
    expect(screen.getByText('41')).toBeTruthy();
    expect(screen.getByText(en.age.ago(4000))).toBeTruthy();
    // Only what Kyubi has (owner 2026-11-22): no context panel, no Ontology tab.
    expect(screen.queryByRole('region', { name: m.context })).toBeNull();
    expect(screen.queryByRole('button', { name: m.tabs.ontology })).toBeNull();
    expect(document.body.textContent).not.toMatch(/not available|in this version/iu);
  });

});
