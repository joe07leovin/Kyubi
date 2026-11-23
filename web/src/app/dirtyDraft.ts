import { createContext, useContext, useEffect, useState } from 'react';
import { en } from '../strings/en';

export const DraftEdits = createContext<(id: string, dirty: boolean) => void>(() => undefined);
export const DraftCanLeave = createContext<() => boolean>(() => true);

export function useDraftEdits() {
  const [dirty, setDirty] = useState<ReadonlySet<string>>(() => new Set());
  const [register] = useState(() => (id: string, changed: boolean) => {
    setDirty((previous) => {
      if (previous.has(id) === changed) { return previous; }
      const next = new Set(previous);
      if (changed) { next.add(id); } else { next.delete(id); }
      return next;
    });
  });
  return { dirty: dirty.size > 0, register };
}

export function useMarkDraft(id: string, dirty: boolean) {
  const register = useContext(DraftEdits);
  useEffect(() => {
    register(id, dirty);
    return () => { register(id, false); };
  }, [id, dirty, register]);
}

/** Protect local keystrokes without writing values, including secrets, to browser storage. */
export function useDiscardGuard(dirty: boolean) {
  const allow = () => !dirty || window.confirm(en.unsaved.discard);
  useEffect(() => {
    if (!dirty) { return; }
    const beforeUnload = (event: BeforeUnloadEvent) => { event.preventDefault(); };
    let current = window.location.hash;
    let approved: string | null = null;
    const click = (event: MouseEvent) => {
      const link = event.target instanceof Element ? event.target.closest<HTMLAnchorElement>('a[href^="#/"]') : null;
      if (link === null || link.hash === window.location.hash || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) { return; }
      if (!window.confirm(en.unsaved.discard)) { event.preventDefault(); event.stopPropagation(); } else { approved = link.hash; }
    };
    const historyChange = (event: Event) => {
      const next = window.location.hash;
      if (next === current) { return; }
      if (event.type === 'popstate' && next !== approved && !window.confirm(en.unsaved.discard)) {
        window.history.pushState(null, '', current);
        event.stopImmediatePropagation();
      } else {
        current = next;
        approved = null;
      }
    };
    window.addEventListener('beforeunload', beforeUnload);
    document.addEventListener('click', click, true);
    window.addEventListener('popstate', historyChange, true);
    window.addEventListener('hashchange', historyChange, true);
    return () => {
      window.removeEventListener('beforeunload', beforeUnload);
      document.removeEventListener('click', click, true);
      window.removeEventListener('popstate', historyChange, true);
      window.removeEventListener('hashchange', historyChange, true);
    };
  }, [dirty]);
  return allow;
}
