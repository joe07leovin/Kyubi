import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { Client, type Fetch } from '../api/client';
import { base64 } from '../api/upload';
import { en } from '../strings/en';
import { expectAccessible } from '../test/a11y';
import { Upload } from './Upload';

const t = en.documents;
const OK = 200;
const REFUSED = 413;

function client(status: number, sent: unknown[]): Client {
  const fetcher: Fetch = (path, init) => {
    const body: unknown = typeof init.body === 'string' ? JSON.parse(init.body) : null;
    sent.push({ path, body });
    const reply = status === OK ? { version: 'a'.repeat(64), name: 'pump.pdf', kind: 'datasheet', known: false } : { error: 'too_large' };
    return Promise.resolve(new Response(JSON.stringify(reply), { status, headers: { 'content-type': 'application/json' } }));
  };
  return new Client('token', fetcher);
}

function shown(c: Client, from: string | null) {
  return render(<QueryClientProvider client={new QueryClient()}><Upload client={c} from={from} /></QueryClientProvider>);
}

describe('the one upload flow', () => {
  it('encodes bytes the way the engine decodes them', async () => {
    expect(await base64(new Blob(['P&ID']))).toBe(btoa('P&ID'));
  });
  it('sends a chosen file with the place it was added from and says it is kept', async () => {
    const sent: unknown[] = [];
    const view = shown(client(OK, sent), 'machine:P-101');
    await userEvent.upload(screen.getByLabelText(t.upload), new File(['%PDF'], 'pump.pdf'));
    await waitFor(() => { expect(screen.getByRole('status').textContent).toBe(t.uploaded('pump.pdf', false)); });
    expect(sent).toEqual([{ path: '/v1/documents/upload', body: { name: 'pump.pdf', kind: null, from: 'machine:P-101', content: btoa('%PDF') } }]);
    expectAccessible(view.container);
  });
  it('says plainly when the engine refuses a file', async () => {
    shown(client(REFUSED, []), null);
    await userEvent.upload(screen.getByLabelText(t.upload), new File(['x'], 'big.pdf'));
    await waitFor(() => { expect(screen.getByRole('status').textContent).toBe(t.uploadRefused('big.pdf')); });
  });
});
