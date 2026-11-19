import type { ReactNode } from 'react';
import { EmptyState } from '../components/EmptyState';
import { en } from '../strings/en';
import type { Polled } from './engine';

/**
 * Loading, refusal and no-answer states the same way on every screen. With no answer nothing
 * is shown: an old value is never left on screen as if it were live.
 */
export function Show<T>({ state, children }: { readonly state: Polled<T>; readonly children: (data: T, at: number) => ReactNode }) {
  switch (state.kind) {
    case 'loading':
      return (
        <p className="empty" role="status">
          {en.loading}
        </p>
      );
    case 'refused':
      return <EmptyState text={en.refused[state.code]} />;
    case 'unreachable':
      return <EmptyState text={en.unreachable.panel} />;
    case 'ready':
      return children(state.data, state.at);
  }
}
