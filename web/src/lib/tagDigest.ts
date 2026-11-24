// The digest of exactly these tags, as the engine computes it for a placing (sorted
// "source<TAB>address" lines, SHA-256, hex): the page names the tags it shows, the engine
// refuses a set that changed since.
import type { TagRef } from '../api/types';

const HEX = 16;
const WIDTH = 2;

export async function tagDigest(tags: readonly TagRef[]): Promise<string> {
  const lines = tags.map((t) => `${t.device}\t${t.address}`).sort();
  const bytes = new Uint8Array(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(lines.join('\n'))));
  return Array.from(bytes, (b) => b.toString(HEX).padStart(WIDTH, '0')).join('');
}
