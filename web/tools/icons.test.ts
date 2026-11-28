// One icon set (owner 2026-11-22): every icon on the screens is drawn by components/Icon.tsx
// (Lucide) and every adapter picture by components/AdapterIcon.tsx. Any other <svg> in the
// screens must be a chart or a wire map, named here; a new hand-drawn icon fails.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { describe, expect, it } from 'vitest';

const src = join(import.meta.dirname, '..', 'src');
const ICONS = new Set(['components/Icon.tsx', 'components/AdapterIcon.tsx']);
/** Drawings that are data, not icons: charts, the flow wires, and a document drawn as a diagram. */
const DRAWINGS = new Set(['features/model/DocumentDiagram.tsx', 'components/RelationChart.tsx', 'features/model/Relationships.tsx', 'features/site/ReadingList.tsx', 'components/FlowMap.tsx', 'components/SiteFlow.tsx']);

function files(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? files(path) : /\.tsx?$/u.test(name) && !/\.test\.tsx?$/u.test(name) ? [path] : [];
  });
}

const sources = files(src).map((path) => ({ file: relative(src, path).split('\\').join('/'), text: readFileSync(path, 'utf8') }));

describe('Icons', () => {
  it('only Icon and AdapterIcon draw icons; other drawings are charts', () => {
    const drawing = sources.filter((s) => s.text.includes('<svg') && !ICONS.has(s.file) && !DRAWINGS.has(s.file)).map((s) => s.file);
    expect(drawing).toEqual([]);
  });

  it('only Icon imports the icon set', () => {
    const importing = sources.filter((s) => s.text.includes("from 'lucide-react'") && s.file !== 'components/Icon.tsx').map((s) => s.file);
    expect(importing).toEqual([]);
  });
});
