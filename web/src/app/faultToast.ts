import { useEffect, useState } from 'react';
import type { Fault } from '../lib/notifications';
import { after } from '../lib/timers';

const keyOf = (fault: Fault) => JSON.stringify([fault.id, fault.since]);

/** An initial poll reports existing notices. A subsequent transition may announce a new one, for
 * `noticeMs` (the engine's screen setting); the fault banner on Home and Site stays meanwhile. */
export function useFaultToast(faults: readonly Fault[], ready: boolean, panelOpen: boolean, noticeMs: number) {
  const [seen, setSeen] = useState<readonly string[] | null>(null);
  const [active, setActive] = useState<Fault | null>(null);
  const keys = faults.map(keyOf);
  if (ready && (keys.length !== seen?.length || keys.some((key) => !seen.includes(key)))) {
    const latest = seen === null || panelOpen ? undefined : faults.find((fault) => !seen.includes(keyOf(fault)));
    setSeen(keys);
    if (latest !== undefined) { setActive(latest); }
    else if (active !== null && (panelOpen || !faults.some((fault) => keyOf(fault) === keyOf(active)))) { setActive(null); }
  }
  if (panelOpen && active !== null) { setActive(null); }
  useEffect(() => {
    if (active === null) { return; }
    return after(noticeMs, () => { setActive(null); });
  }, [active, noticeMs]);
  return { fault: panelOpen ? null : active, dismiss: () => { setActive(null); } };
}
