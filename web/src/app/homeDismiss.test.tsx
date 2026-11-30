// Home's top area (owner 2026-11-30): the fault banner closes per fault and comes back when a
// fault changes; the map folds to its title row and stays so for this viewer; map boxes say their
// state by tint and name, never a badge; the bell is an icon with its name for screen readers.
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { faultKeys, faultsDismissed } from '../components/FaultBanner';
import { FlowMap, type FlowNode } from '../components/FlowMap';
import { Panel } from '../components/Panel';
import { TopBar } from '../components/TopBar';
import type { Fault, NotificationState } from '../lib/notifications';
import { en } from '../strings/en';
import { expectAccessible } from '../test/a11y';
import { foldPanel, parseSaved } from './preferences';

const AT = 1_763_400_000_000;
const fault = (id: string, since: number | null): Fault => ({ id, name: id, reason: `${id} refused`, since, reaches: '', action: { label: en.r2.openSource, href: '#/site' } });
const open = (...faults: readonly Fault[]): NotificationState => ({ kind: 'faults', faults });

describe('closing the fault banner', () => {
  it('stays closed for the same faults and shows again when a fault changes', () => {
    const stopped = fault('source:press', AT);
    const closed = faultKeys(open(stopped));
    expect(faultsDismissed(open(stopped), closed)).toBe(true);
    // The same source stops again later: a later time is a new fault.
    expect(faultsDismissed(open(fault('source:press', AT + 60_000)), closed)).toBe(false);
    // Another fault opens beside the closed one.
    expect(faultsDismissed(open(stopped, fault('output:lake', AT)), closed)).toBe(false);
    // The other fault ends: the one still open was closed, so the banner stays closed.
    const both = faultKeys(open(stopped, fault('output:lake', AT)));
    expect(faultsDismissed(open(stopped), both)).toBe(true);
  });

  it('keeps only the faults open at the last close, and nothing when none is open', () => {
    expect(faultKeys(open(fault('a', AT), fault('b', null)))).toHaveLength(2);
    expect(faultKeys({ kind: 'clear' })).toEqual([]);
    expect(faultsDismissed({ kind: 'clear' }, [])).toBe(false);
    expect(faultsDismissed(open(), [])).toBe(false);
  });
});

describe('viewer preferences', () => {
  it('reads each kept field on its own and drops what is not a list of words', () => {
    expect(parseSaved({ theme: 'dark', askOpen: true, dismissedFaults: ['x', 3], folded: ['home.map'] }))
      .toEqual({ theme: 'dark', askOpen: true, dismissedFaults: ['x'], folded: ['home.map'] });
    expect(parseSaved({ theme: 'light' })).toEqual({ theme: 'light', askOpen: false, dismissedFaults: [], folded: [] });
    expect(parseSaved('nonsense')).toEqual({ theme: null, askOpen: false, dismissedFaults: [], folded: [] });
  });

  it('folds a panel once and opens it again', () => {
    const folded = foldPanel(foldPanel([], 'home.map', true), 'home.map', true);
    expect(folded).toEqual(['home.map']);
    expect(foldPanel(folded, 'home.map', false)).toEqual([]);
  });
});

describe('a panel the viewer can fold', () => {
  it('is the same panel as a plain one: one header, only the title becomes the fold button', () => {
    // Drawn once (components drawn once): never a second copy of the header for the foldable case.
    const source = readFileSync(join(dirname(fileURLToPath(import.meta.url)), '../components/Panel.tsx'), 'utf8');
    expect(source.match(/<header[\s>]/g)).toHaveLength(1);
    expect(source.match(/<section[\s>]/g)).toHaveLength(1);
    const head = (fold?: { folded: boolean; onFold: () => void }) => {
      const view = render(<Panel title="Map" sub="All sites" actions={<p>Pick one</p>} fold={fold}><p>body</p></Panel>);
      const header = view.container.querySelector('header');
      const html = header?.outerHTML.replace(/<button[^>]*>|<\/button>|<svg[\s\S]*?<\/svg>/g, '');
      view.unmount();
      return html;
    };
    expect(head({ folded: false, onFold: () => undefined })).toBe(head());
  });

  it('shows only its title row while folded and says so to a screen reader', () => {
    const onFold = vi.fn();
    const view = render(<Panel title="How the sites connect" actions={<p className="help">Pick one</p>} fold={{ folded: false, onFold }}><p>map</p></Panel>);
    const toggle = screen.getByRole('button', { name: 'How the sites connect' });
    expect(toggle.getAttribute('aria-expanded')).toBe('true');
    expect(screen.getByText('map')).toBeTruthy();
    fireEvent.click(toggle);
    expect(onFold).toHaveBeenCalledWith(true);
    view.rerender(<Panel title="How the sites connect" actions={<p className="help">Pick one</p>} fold={{ folded: true, onFold }}><p>map</p></Panel>);
    expect(screen.getByRole('button', { name: 'How the sites connect' }).getAttribute('aria-expanded')).toBe('false');
    expect(screen.getByText('map').closest('[hidden]')).not.toBeNull();
    expect(screen.queryByText('Pick one')).toBeNull();
    expect(screen.getByRole('region', { name: 'How the sites connect' })).toBeTruthy();
    expectAccessible(view.container);
  });
});

describe('map boxes', () => {
  it('carry their state by tint and in their name, never as a badge', () => {
    const nodes: readonly FlowNode[] = [
      { id: 'site', name: 'Simulated site', subtitle: 'Packaging', state: 'stopped' },
      { id: 'box', name: 'simulated-edge', subtitle: 'Kyubi edge', state: 'ok' },
      { id: 'nexo', name: 'Nexo', subtitle: 'Not here', state: 'not_set_up' },
    ];
    const view = render(<FlowMap columns={[{ id: 'all', title: 'Sites', nodes }]} links={[]} selected="site" onSelect={() => undefined} />);
    expect(view.container.querySelectorAll('[data-flow-node] .state')).toHaveLength(0);
    expect(view.container.querySelector('[data-flow-node="site"]')?.getAttribute('data-tone')).toBe('fault');
    expect(screen.getByRole('button', { name: /Simulated site.*Stopped/ })).toBeTruthy();
    expect(screen.getByRole('button', { name: /simulated-edge.*Working/ })).toBeTruthy();
    expectAccessible(view.container);
  });
});

describe('the top bar bell', () => {
  it('is the icon alone, named for a screen reader, with its unread dot', () => {
    const view = render(<TopBar crumb={[{ label: en.r2.allSites }]} box="simulated-edge" askOpen={false} onAsk={() => undefined} noticesOpen={false} onNotices={() => undefined} faultCount={1} warningCount={0} />);
    const bell = screen.getByRole('button', { name: en.notifications.title });
    // The only words in it are its tip, hidden from assistive technology and shown on hover or focus.
    const shown = [...bell.querySelectorAll('*')].filter((el) => el.closest('[aria-hidden="true"]') === null && [...el.childNodes].some((n) => n.nodeType === Node.TEXT_NODE && Boolean(n.textContent?.trim())));
    expect(shown).toHaveLength(0);
    expect(bell.querySelector('.icon-tip')?.textContent).toBe(en.notifications.title);
    expect(bell.querySelector('.notification-dot')?.getAttribute('data-tone')).toBe('fault');
    expect(screen.getByTitle('simulated-edge')).toBeTruthy();
    expectAccessible(view.container);
  });
});
