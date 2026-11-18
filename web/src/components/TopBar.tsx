import type { ReactNode } from 'react';
import { en } from '../strings/en';
export function TopBar({ theme, onTheme, children }: { readonly children?: ReactNode; readonly theme: 'light' | 'dark'; readonly onTheme: () => void }) {
  return <header className="top-bar"><a href="#/">{en.nav.home}</a><div className="acts"><label htmlFor="viewing-role">{en.viewingAs}</label><select id="viewing-role" disabled><option>{en.r2.rolesMissing}</option></select><button type="button" className="btn-2" onClick={onTheme}>{theme === 'light' ? en.r2.dark : en.r2.light}</button>{children}</div></header>;
}
