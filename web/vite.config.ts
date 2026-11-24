// Static files only: no CDN, no external font, no runtime request outside the same origin.
import { defineConfig } from 'vitest/config';
import react from '@vitejs/plugin-react';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const fontRoot = join(import.meta.dirname, 'src/fonts');
// The commit this build was made from, written into every page as <meta name="kyubi-build">, so a
// release check can prove the program serves the screens of the commit it was built from.
function buildId(): string {
  const given = process.env.KYUBI_BUILD_ID;
  if (given !== undefined && given !== '') return given;
  try {
    return execFileSync('git', ['rev-parse', 'HEAD'], { cwd: import.meta.dirname, encoding: 'utf8' }).trim();
  } catch {
    return 'unknown';
  }
}
// Visualisers shipped with Kyubi: each folder in visualisers/ (but shared/) is a package with a
// visualiser.json manifest and its own page, built here like any other page.
const visualiserRoot = join(import.meta.dirname, 'visualisers');
const visualisers = readdirSync(visualiserRoot, { withFileTypes: true }).filter((e) => e.isDirectory() && e.name !== 'shared').map((e) => e.name).sort();

export default defineConfig({
  plugins: [react(), {
    name: 'kyubi-build-id',
    transformIndexHtml(html) {
      return html.replace('</head>', `  <meta name="kyubi-build" content="${buildId()}">\n  </head>`);
    },
  }, {
    // The installed-visualisers catalogue: each manifest with the SHA-256 of its built page, which
    // pins the content-hashed scripts and styles the page loads.
    name: 'visualiser-catalogue',
    writeBundle(options) {
      const out = options.dir ?? 'dist';
      const entries = visualisers.map((id) => {
        const manifest: unknown = JSON.parse(readFileSync(join(visualiserRoot, id, 'visualiser.json'), 'utf8'));
        if (typeof manifest !== 'object' || manifest === null || !('entry' in manifest) || typeof manifest.entry !== 'string') {
          throw new Error(`visualisers/${id}/visualiser.json has no entry page`);
        }
        const page = readFileSync(join(out, 'visualisers', id, manifest.entry));
        return { ...manifest, sha256: createHash('sha256').update(page).digest('hex') };
      });
      writeFileSync(join(out, 'visualisers', 'catalog.json'), `${JSON.stringify({ contract: 'visualiser-v1', visualisers: entries }, null, 2)}\n`);
    },
  }, {
    name: 'local-font-notices',
    generateBundle() {
      const notices = readdirSync(fontRoot, { withFileTypes: true }).filter((entry) => entry.isDirectory()).map((entry) => readFileSync(join(fontRoot, entry.name, 'OFL.txt'), 'utf8'));
      this.emitFile({ type: 'asset', fileName: 'font-licences.txt', source: [readFileSync(join(fontRoot, 'NOTICE.md'), 'utf8'), ...notices].join('\n\n') });
    },
  }],
  base: '/',
  // The logo is bundled from docs/designs/logo, where the owner keeps it.
  server: { fs: { allow: ['.', '../docs/designs/logo'] } },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    assetsInlineLimit: 0,
    modulePreload: { polyfill: false },
    sourcemap: false,
    rollupOptions: {
      input: Object.fromEntries<string>([['main', join(import.meta.dirname, 'index.html')], ...visualisers.map((id): [string, string] => [`visualiser-${id}`, join(visualiserRoot, id, 'index.html')])]),
    },
  },
  test: {
    // Bound concurrent jsdom instances; the keyboard journey retains its ten-second gate.
    maxWorkers: 2,
    environment: 'jsdom',
    globals: true,
    include: ['src/**/*.test.{ts,tsx}', 'tools/**/*.test.ts', 'visualisers/**/*.test.{ts,tsx}'],
    setupFiles: ['src/test/setup.ts'],
  },
});
