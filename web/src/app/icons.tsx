// Kyubi's own line icons for the rail and the screens (no third-party set, no licence to carry):
// one style, drawn on a 24 grid with round caps and joins, shown at 16 or 20 px with a 1.25 px
// stroke at any size (non-scaling stroke, app.css `.k-icon`). Adapter icons are not here: each
// package brings its own as data (components/AdapterIcon.tsx draws it).
import type { ReactNode } from 'react';

function Icon({ children }: { readonly children: ReactNode }) {
  return <svg className="k-icon" viewBox="0 0 24 24" aria-hidden="true">{children}</svg>;
}

export const icons = {
  ask: <Icon><path d="M4 5.5A1.5 1.5 0 0 1 5.5 4h13A1.5 1.5 0 0 1 20 5.5v9a1.5 1.5 0 0 1-1.5 1.5H10l-4.5 4V16A1.5 1.5 0 0 1 4 14.5z" /></Icon>,
  home: <Icon><path d="M4 10.5 12 4l8 6.5V19a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1z" /><path d="M10 20v-5h4v5" /></Icon>,
  site: <Icon><path d="M3 20h18" /><path d="M4 20v-9l5 3v-3l5 3V4h5v16" /><path d="M8 17h1M12 17h1M16.5 17h1" /></Icon>,
  model: <Icon><path d="M10 3h4v4h-4zM4 17h4v4H4zM16 17h4v4h-4z" /><path d="M12 7v4M6 17v-3h12v3" /></Icon>,
  rules: <Icon><path d="M3 12h4l2.5-6 5 12 2.5-6h4" /></Icon>,
  decisions: <Icon><path d="M5 4h14a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1z" /><path d="m8 12.5 3 3 5-6" /></Icon>,
  learning: <Icon><circle cx="7.5" cy="7.5" r="2.4" /><circle cx="16.5" cy="7.5" r="2.4" /><circle cx="12" cy="16.5" r="2.4" /><path d="M9.45 8.7l1.5 5.4M14.55 8.7l-1.5 5.4M9.9 7.5h4.2" /></Icon>,
  vault: <Icon><path d="M4 4h16v15H4zM6 19v1.5M18 19v1.5" /><circle cx="12" cy="11.5" r="3" /><path d="M12 8.5v-1M15 11.5h1" /></Icon>,
  settings: <Icon><path d="M4 7h9M17 7h3M4 17h3M11 17h9" /><circle cx="15" cy="7" r="2" /><circle cx="9" cy="17" r="2" /></Icon>,
};
