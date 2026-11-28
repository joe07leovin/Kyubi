import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import type { DocumentsView } from '../../api/types';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, settings } from '../../test/fakeEngine';
import { Drawings } from './Drawings';

const t = en.documents;
const VERSION = 'ab'.repeat(32);
const view: DocumentsView = {
  documents: [{
    name: 'p101-datasheet.pdf', kind: 'datasheet', version: VERSION, versions: 2, pages: 2, bytes: 2048, at_ms: 1, links: ['machine:P-101'], proposed: ['kind:datasheet', 'area:Pumping station'],
    findings: [
      { kind: 'alarm', subject: 'P-101', value: 'high temperature 80 °C', page: 2, place: 'line 5', sure: 'medium', how: 'rules', relation: null, meaning: null },
      { kind: 'type', subject: 'P-101', value: 'CentrifugalPump', page: 1, place: 'line 3', sure: 'medium', how: 'rules', relation: null, meaning: { id: 20, label: 'centrifugal-pump' } },
    ],
    not_shown: 0, decision: null, digest: 'view-1',
  }],
  not_shown: 0,
  passages: [],
  refused: [{ name: 'scan.pdf', reason: 'the PDF has no text layer (a scan); not read' }],
  model: 'hashed-ngram', indexed: 4, index_bytes: 8192,
};
const reviewed = ok({ state: 'ready', value: { digest: 'd1', expires_at_ms: 1, approval_required: false } });

beforeEach(() => { window.location.hash = '#/model?tab=drawings'; });

describe('From drawings', () => {
  it('shows each finding with its page, reader and how sure, and changes nothing until confirmed', async () => {
    const { node, fake } = engineFor({ 'look:documents': ok(view) }, <Drawings />, { settings: { ...settings, refresh_ms: 60_000 } });
    const { container } = render(node);
    const doc = await screen.findByRole('region', { name: 'p101-datasheet.pdf' });
    expect(within(doc).getByText('high temperature 80 °C')).toBeTruthy();
    expect(within(doc).getByText(t.where(2, 'line 5'))).toBeTruthy();
    // A word the dictionary knows is shown as its concept, with the number and what was written.
    expect(within(doc).getByText('centrifugal-pump')).toBeTruthy();
    // No permanent number is shown; what the file wrote is in the item's details.
    expect(within(doc).queryByText(/\b20\b/u)).toBeNull();
    expect(within(doc).getByText(t.unchanged)).toBeTruthy();
    expect(screen.getByText('scan.pdf')).toBeTruthy();
    expect(fake.calls.some((c) => c.path === '/v1/context/review')).toBe(false);
    expectAccessible(container);
  });

  it('confirms through review and apply on the view it was shown on', async () => {
    const { node, fake } = engineFor({
      'look:documents': ok(view), '/v1/context/review': reviewed, '/v1/context/apply': ok({ id: 'change-1' }), '/v1/jobs/progress': ok({ state: 'complete', result: null }),
    }, <Drawings />, { settings: { ...settings, refresh_ms: 60_000 } });
    render(node);
    fireEvent.click(await screen.findByRole('button', { name: t.confirm(2) }));
    expect(await screen.findByText(t.done)).toBeTruthy();
    const review = fake.calls.find((c) => c.path === '/v1/context/review');
    expect(review?.body).toEqual({ resource: 'model', candidate: { id: `documents.confirm.${VERSION}`, digest: 'view-1' } });
    expect(fake.calls.some((c) => c.path === '/v1/context/apply')).toBe(true);
  });

  it('never confirms findings that were not shown: Confirm waits and says why, Decline stays (UX-04)', async () => {
    const more: DocumentsView = { ...view, documents: view.documents.map((d) => ({ ...d, not_shown: 3 })) };
    const { node, fake } = engineFor({ 'look:documents': ok(more) }, <Drawings />, { settings: { ...settings, refresh_ms: 60_000 } });
    render(node);
    const doc = await screen.findByRole('region', { name: 'p101-datasheet.pdf' });
    const confirm = within(doc).getByRole('button', { name: t.confirm(2) });
    expect(confirm.hasAttribute('disabled')).toBe(true);
    expect(within(doc).getByText(t.unseen(3))).toBeTruthy();
    expect(within(doc).getByRole('button', { name: t.decline }).hasAttribute('disabled')).toBe(false);
    fireEvent.click(confirm);
    expect(fake.calls.some((c) => c.path === '/v1/context/review')).toBe(false);
  });

  it('searches every page and names the page of each passage', async () => {
    const found = { ...view, passages: [{ name: 'p101-datasheet.pdf', version: VERSION, page: 2, text: 'High temperature alarm at 80 °C', score: 412 }] };
    const { node, fake } = engineFor({ 'look:documents': (body) => ({ status: 200, body: body.search === null ? view : found }) }, <Drawings />, { settings: { ...settings, refresh_ms: 60_000 } });
    render(node);
    fireEvent.change(await screen.findByLabelText(t.search), { target: { value: 'alarms for high temperatures' } });
    fireEvent.click(screen.getByRole('button', { name: t.find }));
    expect(await screen.findByText(t.passage('p101-datasheet.pdf', 2))).toBeTruthy();
    await waitFor(() => { expect(fake.calls.some((c) => c.body.search === 'alarms for high temperatures')).toBe(true); });
  });
});
