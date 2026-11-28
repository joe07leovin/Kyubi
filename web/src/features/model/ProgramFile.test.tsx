import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it } from 'vitest';
import contract from '../../api/contract.json';
import { decode, documentFileView } from '../../api/decode';
import type { DocumentFileView, DocumentsView } from '../../api/types';
import { en } from '../../strings/en';
import { expectAccessible } from '../../test/a11y';
import { engineFor, ok, settings } from '../../test/fakeEngine';
import { Drawings } from './Drawings';

const t = en.documents.file;
const sample: DocumentFileView = decode(documentFileView, contract.document_file);
const VERSION = sample.document.version;
const reviewed = ok({ state: 'ready', value: { digest: 'd1', expires_at_ms: 1, approval_required: false } });
const list: DocumentsView = {
  documents: [{ ...sample.document, findings: [], not_shown: sample.total }],
  not_shown: 0, passages: [], refused: [], model: 'hashed-ngram', indexed: 0, index_bytes: 0,
};

beforeEach(() => { window.location.hash = '#/model?tab=drawings'; });

describe('From drawings › a PLC file', () => {
  it('opens a program from the list at its own address, never a table of thousands of rows', async () => {
    const { node } = engineFor({ 'look:documents': ok(list), 'look:document_file': ok(sample) }, <Drawings />);
    render(node);
    const row = await screen.findByRole('region', { name: sample.document.name });
    expect(within(row).getByText(en.documents.adds(sample.total))).toBeTruthy();
    expect(within(row).queryByRole('table')).toBeNull();
    fireEvent.click(within(row).getByRole('button', { name: en.documents.openOf(sample.document.name) }));
    expect(window.location.hash).toContain(`document=${VERSION}`);
    expect(await screen.findByRole('heading', { name: sample.document.name })).toBeTruthy();
  });

  it('shows the file and its one action, the machines it describes from the plant, and every finding once', async () => {
    window.location.hash = `#/model?tab=drawings&document=${VERSION}`;
    const { node, fake } = engineFor({ 'look:document_file': ok(sample), '/v1/context/review': reviewed, '/v1/context/apply': ok({ id: 'c1' }), '/v1/jobs/progress': ok({ state: 'complete', result: null }) }, <Drawings />, { settings: { ...settings, refresh_ms: 60_000 } });
    const { container } = render(node);
    // The file: what it is, without pages, and where it would be filed, said once.
    expect(await screen.findByText(t.meta(sample.document.bytes, sample.document.versions, sample.document.versions))).toBeTruthy();
    expect(screen.getByText(t.unfiled)).toBeTruthy();
    const fileIt = screen.getByRole('button', { name: t.fileTo(['DRV-A1', 'FPR-A3']) });
    // The machines: the plant's name and its tags the file explains; one not in the plant says so.
    const machines = screen.getByRole('table', { name: t.machines(2) });
    expect(within(machines).getByText('DRV-A1')).toBeTruthy();
    expect(within(machines).getByText('DRV-A1/speed')).toBeTruthy();
    expect(within(machines).getByText(t.ofTags(2, 3))).toBeTruthy();
    expect(within(machines).getByText('DRIVES, line 12')).toBeTruthy();
    expect(within(machines).getByText(t.notInPlant)).toBeTruthy();
    // A place in a program is a line, never a page.
    expect(container.textContent).not.toMatch(/\bpage \d/u);
    // All findings, folded: the copy named once beside its original.
    expect(screen.getByText(t.all(5_012))).toBeTruthy();
    expect(screen.getByText(t.folded(2_506))).toBeTruthy();
    expect(screen.getByText(t.copies(['alarmFQ1Bkp']))).toBeTruthy();
    expectAccessible(container);
    // Filing is the one action, reviewed and applied on the view it was shown on.
    fireEvent.click(fileIt);
    await waitFor(() => {
      expect(fake.calls.find((c) => c.path === '/v1/context/review')?.body).toEqual({ resource: 'model', candidate: { id: `documents.confirm.${VERSION}`, digest: sample.document.digest } });
    });
    expect(await screen.findByText(t.done)).toBeTruthy();
  });

  it('asks the engine for the words and the next page, and counts what matches', async () => {
    window.location.hash = `#/model?tab=drawings&document=${VERSION}`;
    const { node, fake } = engineFor({ 'look:document_file': ok(sample) }, <Drawings />, { settings: { ...settings, refresh_ms: 60_000 } });
    render(node);
    fireEvent.click(await screen.findByText(t.all(5_012)));
    const asked = () => fake.calls.filter((c) => c.body.operation === 'document_file').map((c) => [c.body.search, c.body.after]);
    expect(asked().at(-1)).toEqual([null, 0]);
    fireEvent.click(screen.getByRole('button', { name: en.pager.next }));
    await waitFor(() => { expect(asked().at(-1)).toEqual([null, 50]); });
    // The list stays open on the new page.
    await userEvent.type(await screen.findByLabelText(t.find), 'alarmFQ1Bkp');
    fireEvent.click(screen.getByRole('button', { name: en.documents.find }));
    await waitFor(() => { expect(asked().at(-1)).toEqual(['alarmFQ1Bkp', 0]); });
  });

  it('shows the kind proposed for each machine from Decisions › Kinds and sends the person there to decide', async () => {
    window.location.hash = `#/model?tab=drawings&document=${VERSION}`;
    const kinds = {
      items: [{ machine: sample.machines[0]?.machine, now: null, best: { kind: 'drive', percent: 85, reasons: ['LINE-A-program.xml types it DriveStatusX (DRIVES, line 12)'] }, runner_up: null, won_by: 'documents', overruled: [], would_decide: null }],
      total: 1, undecided: 0, rules: [], view: 'v1', digest: 'k1',
    };
    const { node } = engineFor({ 'look:document_file': ok(sample), 'look:machine_kind_proposals': ok(kinds) }, <Drawings />);
    render(node);
    expect(await screen.findByText(t.kindProposed('drive', 85))).toBeTruthy();
    expect(screen.getByRole('link', { name: t.decideKindOf('DRV-A1') }).getAttribute('href')).toBe('#/decisions?filter=kinds');
    expect(screen.getByText(t.kindNotInPlant)).toBeTruthy();
  });

  it('says where it is filed once a person decided, and offers no second filing', async () => {
    window.location.hash = `#/model?tab=drawings&document=${VERSION}`;
    const filed = { ...sample, document: { ...sample.document, decision: { confirmed: true, by: 'engineer', at_ms: 1 } } };
    const { node } = engineFor({ 'look:document_file': ok(filed) }, <Drawings />);
    render(node);
    expect(await screen.findByText(t.filed('engineer'))).toBeTruthy();
    expect(screen.queryByRole('button', { name: t.fileTo(['DRV-A1', 'FPR-A3']) })).toBeNull();
  });
});
