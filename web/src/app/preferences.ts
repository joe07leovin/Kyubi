import { useEffect, useMemo, useState } from 'react';
import type { Preferences } from '../components/Preferences';

// There is one local viewer today. Preferences are isolated by browser profile and front-door
// origin. Future authenticated viewer IDs extend this key; tokens never enter localStorage.
const KEY = 'kyubi.viewer.preferences.v1';
type Saved = Pick<Preferences, 'theme' | 'askOpen' | 'dismissedFault'>;
const initial: Saved = { theme: 'light', askOpen: false, dismissedFault: null };
function read(): Saved {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    if (typeof value !== 'object' || value === null || !('theme' in value) || !('askOpen' in value) || !('dismissedFault' in value)) { return initial; }
    return { theme: value.theme === 'dark' ? 'dark' : 'light', askOpen: value.askOpen === true, dismissedFault: typeof value.dismissedFault === 'string' ? value.dismissedFault : null };
  } catch { return initial; }
}
export function useViewerPreferences(): Preferences {
  const [saved, set] = useState(read);
  useEffect(() => { try { localStorage.setItem(KEY, JSON.stringify(saved)); } catch { /* A private/read-only browser still works for this visit. */ } }, [saved]);
  useEffect(() => { document.documentElement.dataset.theme = saved.theme; }, [saved.theme]);
  return useMemo(() => ({ ...saved, setTheme: (theme) => { set((old) => ({ ...old, theme })); }, setAskOpen: (askOpen) => { set((old) => ({ ...old, askOpen })); }, dismissFault: (dismissedFault) => { set((old) => ({ ...old, dismissedFault })); } }), [saved]);
}
