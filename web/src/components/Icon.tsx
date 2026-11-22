// Every icon on the screens comes from here (owner 2026-11-22): Lucide (ISC licence, bundled from
// npm, no network), drawn at 16 or 20 px with a 1.5 px stroke at any size. Adapter pictures are
// package data and drawn by AdapterIcon in the same style. A test refuses any other icon.
import { Activity, Archive, Brain, Factory, House, MessageSquare, Network, SlidersHorizontal, SquareCheckBig, Vault, X } from 'lucide-react';
import type { LucideIcon } from 'lucide-react';

const shapes = {
  home: House,
  site: Factory,
  model: Network,
  rules: Activity,
  decisions: SquareCheckBig,
  learning: Brain,
  vault: Vault,
  log: Archive,
  settings: SlidersHorizontal,
  ask: MessageSquare,
  close: X,
} satisfies Record<string, LucideIcon>;

export type IconName = keyof typeof shapes;

/** One icon by name: 16 px in text and buttons, 20 px in the rail; decorative (the label names it). */
export function Icon({ name, size = 16 }: { readonly name: IconName; readonly size?: 16 | 20 }) {
  const Shape = shapes[name];
  return <Shape className="k-icon" size={size} strokeWidth={1.5} absoluteStrokeWidth aria-hidden="true" focusable="false" />;
}
