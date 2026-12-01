// PROTOTYPE (main-work/setup-prototype): the fixtures the browser checks' fake answers with decode
// as the screens expect, and the two new set-up parts draw them and send a person's changes.
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import * as d from '../../api/decode';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok } from '../../test/fakeEngine';
import confirmed from '../../../cypress/fixtures/prototype/knowledge-confirmed.json';
import empty from '../../../cypress/fixtures/prototype/knowledge-empty.json';
import reading from '../../../cypress/fixtures/prototype/knowledge-reading.json';
import words from '../../../cypress/fixtures/prototype/knowledge-words.json';
import connect from '../../../cypress/fixtures/prototype/connect.json';
import { ConnectSystem } from './ConnectSystem';
import { KnowledgeStep } from './KnowledgeStep';

const k = en.setup.knowledge;
const c = en.setup.connect;

const connectView = (transport: 'rest' | 'sql') => ({
  categories: connect.categories, transports: connect.transports, profiles: connect.profiles,
  fields: connect.fields[transport], stores: transport === 'sql', reached: connect.reached[transport],
  links: transport === 'sql' ? [] : connect.links, tables: transport === 'sql' ? connect.tables : null,
  dry_run: connect.dry_run[transport], digest: `connect-${transport}`,
});

afterEach(() => {
  window.location.hash = '';
});

describe('prototype fixtures', () => {
  it('decode as the screens read them', () => {
    for (const view of [empty, reading, confirmed, words]) {
      expect(d.decode(d.plantKnowledgeView, view).phase).toBe(view.phase);
    }
    expect(d.decode(d.connectSystemView, connectView('rest')).links).toHaveLength(connect.links.length);
    expect(d.decode(d.connectSystemView, connectView('sql')).tables?.existing.filter((f) => !f.fits)).toHaveLength(3);
  });
});

describe('Plant knowledge (prototype)', () => {
  it('shows each file read or not with why, the machines by area, and confirms only the ticked ones', async () => {
    const { fake, node } = engineFor({ 'look:plant_knowledge': ok(reading), '/v1/set-up/knowledge': ok(confirmed) }, <KnowledgeStep back={() => undefined} onDone={() => undefined} />);
    const { container } = render(node);
    expect(await screen.findByRole('heading', { name: k.found(27) })).toBeTruthy();
    expect(screen.getByText('LINE-B-program.zap17').closest('tr')?.getAttribute('data-tone')).toBe('warn');
    expect(screen.getByRole('checkbox', { name: k.confirmOf('P-102') })).toHaveProperty('checked', false);
    expectAccessible(container);
    fireEvent.click(screen.getByRole('button', { name: k.confirmMachines(25) }));
    await waitFor(() => {
      expect(fake.calls.find((call) => call.path === '/v1/set-up/knowledge')?.body).toEqual({ change: 'confirm_machines', machines: ['T-100', 'P-101', 'VSD-1', 'V-12', 'FPR-A3'] });
    });
  });

  it('without documents, proposes parts from words with their evidence', async () => {
    const { node } = engineFor({ 'look:plant_knowledge': ok(words) }, <KnowledgeStep back={() => undefined} onDone={() => undefined} />);
    const { container } = render(node);
    expect(await screen.findByRole('heading', { name: k.proposed(4) })).toBeTruthy();
    expect(screen.getByText(k.yourWords('tank T1'))).toBeTruthy();
    expect(screen.getByRole('button', { name: k.confirmParts(3) })).toBeTruthy();
    expectAccessible(container);
  });
});

describe('Connect a system (prototype)', () => {
  it('maps both ways with the evidence and each row’s decision', async () => {
    window.location.hash = '#/setup?step=sources&connect=map&category=cmms&transport=rest';
    const { node } = engineFor({ 'look:connect_system': ok(connectView('rest')) }, <ConnectSystem direction="in" onSigned={() => undefined} />);
    const { container } = render(node);
    expect(await screen.findByText(c.counts(7, 3, 3))).toBeTruthy();
    expect(screen.getByRole('button', { name: c.confirmOf('VSD-2') })).toBeTruthy();
    expectAccessible(container);
  });

  it('refuses to go on while one of your columns does not fit', async () => {
    window.location.hash = '#/setup?step=sources&connect=map&category=historian&transport=sql&tables=existing';
    const { node } = engineFor({ 'look:connect_system': ok(connectView('sql')) }, <ConnectSystem direction="in" onSigned={() => undefined} />);
    render(node);
    expect(await screen.findByText(c.fitCounts(3, 3))).toBeTruthy();
    expect(screen.getByRole('button', { name: c.nextTry }).hasAttribute('disabled')).toBe(true);
  });
});
