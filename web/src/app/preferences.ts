import { useEffect, useMemo, useState } from 'react';
import type { Preferences } from '../components/Preferences';

// There is one local viewer today. Preferences are isolated by browser profile and front-door
// origin. Future authenticated viewer IDs extend this key; tokens never enter localStorage.
// Per-viewer conveniences only: never engine data.
const KEY = 'kyubi.viewer.preferences.v1';
type Saved = Pick<Preferences, 'askOpen' | 'dismissedFaults' | 'folded'> & { readonly theme: Preferences['theme'] | null };
const initial: Saved = { theme: null, askOpen: false, dismissedFaults: [], folded: [] };
const SYSTEM_DARK = '(prefers-color-scheme: dark)';
const strings = (value: unknown): readonly string[] => Array.isArray(value) ? value.filter((item): item is string => typeof item === 'string') : [];
/** What was kept, each field on its own: a missing or foreign field falls back alone, never the rest. */
export function parseSaved(value: unknown): Saved {
  if (typeof value !== 'object' || value === null) { return initial; }
  const field = (name: string): unknown => name in value ? Reflect.get(value, name) : undefined;
  const kept = field('theme');
  const theme = kept === 'dark' || kept === 'light' ? kept : null;
  return { theme, askOpen: field('askOpen') === true, dismissedFaults: strings(field('dismissedFaults')), folded: strings(field('folded')) };
}
/** The folded panels after one panel is folded or opened; each id at most once. */
export const foldPanel = (folded: readonly string[], panel: string, fold: boolean): readonly string[] => {
  const others = folded.filter((id) => id !== panel);
  return fold ? [...others, panel] : others;
};
function read(): Saved {
  try { return parseSaved(JSON.parse(localStorage.getItem(KEY) ?? 'null')); } catch { return initial; }
}
export function useViewerPreferences(): Preferences {
  const [saved, set] = useState(read);
  const [dark, setDark] = useState(() => window.matchMedia(SYSTEM_DARK).matches);
  useEffect(() => {
    const media = window.matchMedia(SYSTEM_DARK);
    const change = (event: MediaQueryListEvent) => { setDark(event.matches); };
    media.addEventListener('change', change);
    return () => { media.removeEventListener('change', change); };
  }, []);
  useEffect(() => { try { localStorage.setItem(KEY, JSON.stringify(saved)); } catch { /* A private/read-only browser still works for this visit. */ } }, [saved]);
  useEffect(() => {
    if (saved.theme === null) { document.documentElement.removeAttribute('data-theme'); }
    else { document.documentElement.dataset.theme = saved.theme; }
  }, [saved.theme]);
  return useMemo(() => ({
    ...saved,
    theme: saved.theme ?? (dark ? 'dark' : 'light'),
    setTheme: (theme) => { set((old) => ({ ...old, theme })); },
    setAskOpen: (askOpen) => { set((old) => ({ ...old, askOpen })); },
    dismissFaults: (dismissedFaults) => { set((old) => ({ ...old, dismissedFaults })); },
    setFolded: (panel, fold) => { set((old) => ({ ...old, folded: foldPanel(old.folded, panel, fold) })); },
  }), [dark, saved]);
}
