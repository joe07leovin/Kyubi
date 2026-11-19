import { cleanup } from '@testing-library/react';
import { afterEach, beforeEach } from 'vitest';

afterEach(() => {
  cleanup();
});

beforeEach(() => { if (typeof window !== 'undefined') { window.history.replaceState(null, '', '#/'); window.localStorage.clear(); } });
