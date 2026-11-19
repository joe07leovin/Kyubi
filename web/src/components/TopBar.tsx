import type { ReactNode } from 'react';
import type { ViewerView } from '../api/types';
import { en } from '../strings/en';

/**
 * The frame's top row: Home, who is viewing with their role, the theme switch, then the rest
 * (Log out). A role comes with a login, so the other roles are listed but cannot be chosen here.
 */
export function TopBar({ theme, onTheme, viewer, children }: { readonly children?: ReactNode; readonly theme: 'light' | 'dark'; readonly onTheme: () => void; readonly viewer: ViewerView | null }) {
  const current = viewer?.role ?? '';
  return (
    <header className="top-bar">
      <a href="#/">{en.nav.home}</a>
      <div className="acts">
        <label className="role-pick">
          <span>{en.viewingAs}</span>
          <select className="select" value={current} disabled={viewer === null} onChange={() => undefined}>
            {viewer === null ? <option value="">{en.viewer.unknown}</option> : null}
            {viewer?.roles.map((role) => (
              <option key={role} value={role} disabled={role !== current}>
                {role === current ? en.viewer.you(viewer.person, role) : en.viewer.other(role)}
              </option>
            ))}
          </select>
        </label>
        <button type="button" className="btn-2" onClick={onTheme}>{theme === 'light' ? en.r2.dark : en.r2.light}</button>
        {children}
      </div>
    </header>
  );
}
