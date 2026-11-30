import { describe, expect, it } from 'vitest';
import type { DestinationView, SourcesView } from '../api/types';
import { en } from '../strings/en';
import { sources } from '../test/samples';
import { NEXO_SETUP_HREF, siteFlow, type Connection, type NexoLink } from './site';

const AT = sources.at_ms;
const STALE = 60_000;
const output = (id: string, state: string | null, cause: string | null = null): DestinationView => ({ id, profile: { adapter: 'example-webhook', version: '1', protocol: 'Webhook', address: 'example.test', tags: 0, enabled: true, presentation: null }, state, cause, at_ms: AT, backlog: 0, down_since_ms: null });
const view = (outputs: readonly DestinationView[]): SourcesView => ({ ...sources, overview: { ...sources.overview, outputs } });

describe('siteFlow, all sites', () => {
  it('without a Nexo: site → its Kyubi box → its outputs; the Nexo column stays, not set up, with nothing through it', () => {
    const flow = siteFlow(view([output('test-db', 'up')]), 'sites', AT, STALE, 'live');
    expect(flow.columns.map((c) => c.title)).toEqual([en.r2.sites, en.r2.boxes, en.r2.nexo, en.r2.outputs]);
    const nexo = flow.columns[2]?.nodes ?? [];
    expect(nexo).toHaveLength(1);
    expect(nexo[0]?.state).toBe('not_set_up');
    expect(nexo[0]?.action).toEqual({ label: en.r2.nexoSetUp, href: NEXO_SETUP_HREF });
    expect(flow.links.map((l) => [l.from, l.to])).toEqual([['site:plant', 'edge:edge'], ['edge:edge', 'output:test-db']]);
    // Data never skips a box, and nothing goes through a Nexo that is not there.
    expect(flow.links.some((l) => l.from === 'site:plant' && l.to.startsWith('output:'))).toBe(false);
    expect(flow.links.some((l) => l.from === nexo[0]?.id || l.to === nexo[0]?.id)).toBe(false);
  });

  it('with a Nexo: the box sends to it and enterprise outputs leave from the Nexo', () => {
    const link: NexoLink = { id: 'group', name: 'Group', state: 'ok', outputs: [output('lake', 'up')] };
    const flow = siteFlow(view([output('test-db', 'up')]), 'sites', AT, STALE, 'live', link);
    expect(flow.columns[2]?.nodes.map((n) => n.id)).toEqual(['nexo:group']);
    expect(flow.columns[3]?.nodes.map((n) => n.id)).toEqual(['output:test-db', 'nexo-output:lake']);
    expect(flow.links.map((l) => [l.from, l.to])).toEqual([
      ['site:plant', 'edge:edge'], ['edge:edge', 'output:test-db'], ['edge:edge', 'nexo:group'], ['nexo:group', 'nexo-output:lake'],
    ]);
  });

  it('one output stopped: its link from the box is broken, the others are not, and the site is stopped (red), not amber', () => {
    const flow = siteFlow(view([output('test-db', 'down', 'refused'), output('lake', 'up')]), 'sites', AT, STALE, 'live');
    const states = Object.fromEntries(flow.links.map((l) => [l.to, l.state]));
    expect(states['output:test-db']).toBe('broken');
    expect(states['output:lake']).not.toBe('broken');
    expect(flow.columns[0]?.nodes[0]?.state).toBe('stopped');
  });

  it('a stopped source makes the site stopped; a stale one only late', () => {
    const withSource = (state: SourcesView['sources'][number]['state']): SourcesView => ({ ...view([output('test-db', 'up')]), sources: sources.sources.map((source, index) => index === 0 ? { ...source, state } : { ...source, state: 'up', last_received_ms: AT }) });
    expect(siteFlow(withSource('stopped'), 'sites', AT, STALE, 'live').columns[0]?.nodes[0]?.state).toBe('stopped');
    expect(siteFlow(withSource('retrying'), 'sites', AT, STALE, 'live').columns[0]?.nodes[0]?.state).toBe('stopped');
    expect(siteFlow(withSource('stale'), 'sites', AT, STALE, 'live').columns[0]?.nodes[0]?.state).toBe('warning');
  });

  it("Kyubi's own box and its link follow the connection: working only while live", () => {
    const box = (connection: Connection) => {
      const flow = siteFlow(view([output('test-db', 'up')]), 'sites', AT, STALE, connection);
      return [flow.columns[1]?.nodes[0]?.state, flow.links.find((l) => l.to.startsWith('edge:'))?.state];
    };
    expect(box('live')).toEqual(['ok', 'ok']);
    expect(box('stale')).toEqual(['warning', 'late']);
    expect(box('offline')).toEqual(['stopped', 'broken']);
  });

  it('an output switched off is Off, never "In testing"', () => {
    const off: DestinationView = { ...output('test-db', 'up'), profile: { ...output('test-db', 'up').profile, enabled: false } };
    const flow = siteFlow(view([off]), 'sites', AT, STALE, 'live');
    const node = flow.columns[3]?.nodes[0];
    expect(node?.state).toBe('off');
    expect(en.r2.flowStates[node?.state ?? 'ok']).toBe('Off');
    expect(flow.links.find((l) => l.to === 'output:test-db')?.state).toBe('off');
  });

  it('a held output: its link is drawn held, never late, on both maps', () => {
    const outputs = view([output('held-lake', 'held', 'held-lake was signed on an older form: sign it again'), output('lake', 'up')]);
    for (const variant of ['sites', 'sources'] as const) {
      const states = Object.fromEntries(siteFlow(outputs, variant, AT, STALE, 'live').links.map((l) => [l.to, l.state]));
      expect(states['output:held-lake']).toBe('held');
      expect(states['output:lake']).toBe('ok');
    }
  });
});
