// Static files only: no CDN, no external font, no runtime request outside the same origin.
import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

const fontRoot = join(import.meta.dirname, 'src/fonts');

export default defineConfig({
  plugins: [react(), {
    name: 'local-font-notices',
    generateBundle() {
      const notices = readdirSync(fontRoot, { withFileTypes: true }).filter((entry) => entry.isDirectory()).map((entry) => readFileSync(join(fontRoot, entry.name, 'OFL.txt'), 'utf8'));
      this.emitFile({ type: 'asset', fileName: 'font-licences.txt', source: [readFileSync(join(fontRoot, 'NOTICE.md'), 'utf8'), ...notices].join('\n\n') });
    },
  }],
  base: '/',
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
    sourcemap: false,
  },
  test: {
    // Bound concurrent jsdom instances; the keyboard journey retains its ten-second gate.
    maxWorkers: 2,
    environment: 'jsdom',
    globals: true,
    include: ['src/**/*.test.{ts,tsx}', 'tools/**/*.test.ts'],
    setupFiles: ['src/test/setup.ts'],
  },
});
