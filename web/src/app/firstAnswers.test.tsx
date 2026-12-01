// The page is busy while a part waits for its first answer, never while a shown answer is asked
// again (captures and screen readers wait on it: a screen half loaded is not the screen).
import { act, render, screen } from '@testing-library/react';
import { QueryClient, QueryClientProvider, useQuery } from '@tanstack/react-query';
import { describe, expect, it } from 'vitest';
import { queryKeys } from '../api/queryKeys';
import { useFirstAnswersPending } from './engine';

function Part({ answer }: { readonly answer: () => Promise<number> }) {
  useQuery({ queryKey: queryKeys.view('part'), queryFn: answer, retry: false });
  return <p>{useFirstAnswersPending() ? 'busy' : 'done'}</p>;
}

describe('first answers', () => {
  it('is busy until the first answer and not while the shown answer is asked again', async () => {
    const cache = new QueryClient();
    let reply: (value: number) => void = () => undefined;
    const answer = () => new Promise<number>((resolve) => { reply = resolve; });
    render(<QueryClientProvider client={cache}><Part answer={answer} /></QueryClientProvider>);
    expect(await screen.findByText('busy')).toBeTruthy();
    await act(async () => { reply(1); await Promise.resolve(); });
    expect(await screen.findByText('done')).toBeTruthy();
    // Asked again while its answer shows: still done.
    await act(async () => { void cache.invalidateQueries({ queryKey: queryKeys.engine }); await Promise.resolve(); });
    expect(cache.isFetching()).toBe(1);
    expect(screen.getByText('done')).toBeTruthy();
    await act(async () => { reply(2); await Promise.resolve(); });
  });
});
