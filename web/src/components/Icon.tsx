// Every icon on the screens comes from here (owner 2026-11-22): Lucide (ISC licence, bundled from
// npm, no network), drawn at 16 or 20 px (tokens) with a 1.5 px stroke at any size. Adapter pictures are
// package data and drawn by AdapterIcon in the same style. A test refuses any other icon.
import { Activity, Archive, Bell, Brain, Check, ChevronDown, ChevronRight, Factory, House, MessageSquare, Network, SlidersHorizontal, SquareCheckBig, Upload, Vault, X } from 'lucide-react';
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
  bell: Bell,
  'chevron-down': ChevronDown,
  'chevron-right': ChevronRight,
  check: Check,
  upload: Upload,
} satisfies Record<string, LucideIcon>;

export type IconName = keyof typeof shapes;

/** One icon by name, decorative (the label names it); its size comes from the tokens: --icon
 * (16 px) in text and buttons, --icon-rail (20 px) in the rail. */
export function Icon({ name }: { readonly name: IconName }) {
  const Shape = shapes[name];
  return <Shape className="k-icon" strokeWidth={STROKE} nonScalingStroke aria-hidden="true" focusable="false" />;
}

/** The one stroke, in px at any size (matches --icon-stroke). */
const STROKE = 1.5;
