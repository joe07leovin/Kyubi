import { createContext, useContext } from 'react';
import type { PanelFold } from './Panel';

export interface Preferences {
  readonly theme: 'light' | 'dark';
  readonly askOpen: boolean;
  /** The faults this viewer closed, each with since when: only those open at the last close, never a growing list. */
  readonly dismissedFaults: readonly string[];
  /** The panels this viewer folded to their title row, by the panel's own id. */
  readonly folded: readonly string[];
  readonly setTheme: (theme: 'light' | 'dark') => void;
  readonly setAskOpen: (open: boolean) => void;
  readonly dismissFaults: (keys: readonly string[]) => void;
  readonly setFolded: (panel: string, folded: boolean) => void;
}
export const PreferencesContext = createContext<Preferences>({ theme: 'light', askOpen: false, dismissedFaults: [], folded: [], setTheme: () => undefined, setAskOpen: () => undefined, dismissFaults: () => undefined, setFolded: () => undefined });
export const usePreferences = () => useContext(PreferencesContext);
/** A panel's fold kept for this viewer under the panel's own id (Panel's `fold`). */
export function usePanelFold(panel: string): PanelFold {
  const { folded, setFolded } = usePreferences();
  return { folded: folded.includes(panel), onFold: (fold) => { setFolded(panel, fold); } };
}
