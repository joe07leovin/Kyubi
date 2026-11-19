import { createContext, useContext } from 'react';

export interface Preferences {
  readonly theme: 'light' | 'dark';
  readonly askOpen: boolean;
  /** One latest dismissed event signature, not an ever-growing event list. */
  readonly dismissedFault: string | null;
  readonly setTheme: (theme: 'light' | 'dark') => void;
  readonly setAskOpen: (open: boolean) => void;
  readonly dismissFault: (signature: string | null) => void;
}
export const PreferencesContext = createContext<Preferences>({ theme: 'light', askOpen: false, dismissedFault: null, setTheme: () => undefined, setAskOpen: () => undefined, dismissFault: () => undefined });
export const usePreferences = () => useContext(PreferencesContext);
