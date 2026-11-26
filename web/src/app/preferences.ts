import { useEffect, useMemo, useState } from 'react';
import type { Preferences } from '../components/Preferences';

// There is one local viewer today. Preferences are isolated by browser profile and front-door
// origin. Future authenticated viewer IDs extend this key; tokens never enter localStorage.
const KEY = 'kyubi.viewer.preferences.v1';
type Saved = Pick<Preferences, 'askOpen' | 'dismissedFault'> & { readonly theme: Preferences['theme'] | null };
const initial: Saved = { theme: null, askOpen: false, dismissedFault: null };
const SYSTEM_DARK = '(prefers-color-scheme: dark)';
function read(): Saved {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    if (typeof value !== 'object' || value === null || !('theme' in value) || !('askOpen' in value) || !('dismissedFault' in value)) { return initial; }
    const theme = value.theme === 'dark' || value.theme === 'light' ? value.theme : null;
    return { theme, askOpen: value.askOpen === true, dismissedFault: typeof value.dismissedFault === 'string' ? value.dismissedFault : null };
  } catch { return initial; }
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
  return useMemo(() => ({ ...saved, theme: saved.theme ?? (dark ? 'dark' : 'light'), setTheme: (theme) => { set((old) => ({ ...old, theme })); }, setAskOpen: (askOpen) => { set((old) => ({ ...old, askOpen })); }, dismissFault: (dismissedFault) => { set((old) => ({ ...old, dismissedFault })); } }), [dark, saved]);
}
