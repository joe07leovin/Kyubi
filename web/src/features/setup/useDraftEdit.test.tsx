// A finished edit goes on once the screen holds the draft it left, even when a poll brought that
// draft before the edit's job was seen to end (the real engine: the first Next did nothing and a
// second press was needed).
import { act, renderHook } from '@testing-library/react';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import type { ReactNode } from 'react';
import { describe, expect, it, vi } from 'vitest';
import type { SetupDraftView, SetupEdit } from '../../api/types';
import type { Outcome } from '../../app/change';
import { Unreachable } from '../../api/client';
import { en } from '../../strings/en';

let finish: (outcome: Outcome) => void = () => undefined;
const setupDraft = vi.fn(() => Promise.resolve({ view: 'v2' }));
vi.mock('../../app/change', async (original) => ({
  ...await original<typeof import('../../app/change')>(),
  useEngineChange: () => () => new Promise<Outcome>((resolve) => { finish = resolve; }),
}));
vi.mock('../../app/engine', () => ({
  useEngine: () => ({ client: { setupDraft }, settings: { change_wait_ms: 500 } }),
}));

const { useDraftEdit } = await import('./useDraftEdit');

const nameEdit: SetupEdit = { edit: 'site_name', name: 'Example Plant' };

// Only the draft's version matters to the hook: the rest is an empty draft.
function draft(view: string): SetupDraftView {
  return { view, draft: { site_name: null, schema: null, site_levels: {}, template: null, stack: [], sources: [], outputs: [], parts: {}, signed: null, changed: null } };
}

function wrapper({ children }: { readonly children: ReactNode }) {
  return <QueryClientProvider client={new QueryClient()}>{children}</QueryClientProvider>;
}

describe('useDraftEdit', () => {
  it('goes on at once when the new draft arrived before the job was seen to end', async () => {
    const done = vi.fn();
    const { result, rerender } = renderHook(({ view }) => useDraftEdit(draft(view), () => undefined), { wrapper, initialProps: { view: 'v1' } });
    act(() => { result.current.submit(nameEdit, done); });
    // A poll brings the draft the edit left while its job is still being asked about.
    rerender({ view: 'v2' });
    expect(done).not.toHaveBeenCalled();
    await act(async () => { finish({ kind: 'done' }); await Promise.resolve(); });
    await vi.waitFor(() => { expect(done).toHaveBeenCalledTimes(1); });
  });

  it('waits for the new draft when the job ends first', async () => {
    const done = vi.fn();
    const { result, rerender } = renderHook(({ view }) => useDraftEdit(draft(view), () => undefined), { wrapper, initialProps: { view: 'v1' } });
    act(() => { result.current.submit(nameEdit, done); });
    await act(async () => { finish({ kind: 'done' }); await Promise.resolve(); });
    expect(done).not.toHaveBeenCalled();
    rerender({ view: 'v2' });
    await vi.waitFor(() => { expect(done).toHaveBeenCalledTimes(1); });
  });

  it('reports a partial change and reloads when the next revision cannot be read', async () => {
    setupDraft.mockRejectedValueOnce(new Unreachable());
    const done = vi.fn();
    const reload = vi.fn();
    const { result } = renderHook(() => useDraftEdit(draft('v1'), reload), { wrapper });
    act(() => { result.current.then(nameEdit, { edit: 'schema', pack: 'isa95' }, done); });
    await act(async () => { finish({ kind: 'done' }); await Promise.resolve(); });
    expect(result.current.busy).toBe(false);
    expect(result.current.problem).toBe(en.changePartial(1, 2));
    expect(setupDraft).toHaveBeenCalled();
    expect(reload).toHaveBeenCalledOnce();
    expect(done).not.toHaveBeenCalled();
  });
});
