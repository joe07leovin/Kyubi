import { useCallback, useSyncExternalStore } from 'react';
const subscribe = (changed: () => void) => {
  window.addEventListener('hashchange', changed);
  window.addEventListener('popstate', changed);
  return () => { window.removeEventListener('hashchange', changed); window.removeEventListener('popstate', changed); };
};
const snapshot = () => window.location.hash;
export function useLocationHash() { return useSyncExternalStore(subscribe, snapshot); }
export function useUrlState(name: string, fallback = ''): readonly [string, (value: string, replace?: boolean) => void] {
  const hash = useLocationHash();
  const query = hash.split('?')[1] ?? '';
  const params = new URLSearchParams(query);
  const value = params.get(name) ?? fallback;
  const set = useCallback((next: string, replace = false) => {
    const [path, query] = window.location.hash.split('?');
    const params = new URLSearchParams(query);
    if (next === '') { params.delete(name); } else { params.set(name, next); }
    const suffix = params.toString();
    const url = `${path ?? '#/'}${suffix === '' ? '' : `?${suffix}`}`;
    if (replace) {
      window.history.replaceState(null, '', url);
    } else {
      window.history.pushState(null, '', url);
    }
    window.dispatchEvent(new HashChangeEvent('hashchange'));
  }, [name]);
  return [value, set];
}
