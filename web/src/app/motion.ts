import { useEffect, useState } from 'react';

const MS_PER_S = 1000;

/** A motion token (`--dur-base`) in milliseconds as the page computes it now: 0 under reduced motion or when unset. */
export function tokenMs(name: string): number {
  const value = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  const amount = Number.parseFloat(value);
  if (!Number.isFinite(amount)) return 0;
  return value.endsWith('ms') ? amount : amount * MS_PER_S;
}

/** Keeps a closing slide-out on screen for one `--dur-base` so it can leave, not vanish: true while it is leaving. */
export function useLeaving(open: boolean): boolean {
  const [shown, setShown] = useState(open);
  // Derived during render (React's pattern for state that follows a prop), not in an effect.
  if (open && !shown) setShown(true);
  if (!open && shown && tokenMs('--dur-base') === 0) setShown(false);
  const leaving = !open && shown;
  useEffect(() => {
    if (!leaving) return undefined;
    const timer = window.setTimeout(() => { setShown(false); }, tokenMs('--dur-base'));
    return () => { window.clearTimeout(timer); };
  }, [leaving]);
  return leaving;
}
