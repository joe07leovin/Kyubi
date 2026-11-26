import { useEffect, useState } from 'react';
import { after } from '../lib/timers';

const MS_PER_S = 1000;

/** A motion token (`--dur-base`) in milliseconds as the page computes it now: 0 under reduced motion or when unset. */
export function tokenMs(name: string): number {
  const value = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
  const amount = Number.parseFloat(value);
  if (!Number.isFinite(amount)) return 0;
  return value.endsWith('ms') ? amount : amount * MS_PER_S;
}

/** Keeps a closing slide-out on screen for one `--dur-base` so it can leave, not vanish: true while it is leaving. */
export function useLeaving(open: boolean, duration = '--dur-base'): boolean {
  const [shown, setShown] = useState(open);
  // Derived during render (React's pattern for state that follows a prop), not in an effect.
  if (open && !shown) setShown(true);
  if (!open && shown && tokenMs(duration) === 0) setShown(false);
  const leaving = !open && shown;
  useEffect(() => {
    if (!leaving) return undefined;
    return after(tokenMs(duration), () => { setShown(false); });
  }, [duration, leaving]);
  return leaving;
}
