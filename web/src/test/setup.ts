import { cleanup } from '@testing-library/react';
import { afterEach, beforeEach, vi } from 'vitest';

if (typeof window !== 'undefined') {
  vi.stubGlobal('matchMedia', (media: string) => Object.assign(new EventTarget(), { media, matches: false }));
}

afterEach(() => {
  cleanup();
});

beforeEach(() => { if (typeof window !== 'undefined') { window.history.replaceState(null, '', '#/'); window.localStorage.clear(); window.sessionStorage.clear(); } });
