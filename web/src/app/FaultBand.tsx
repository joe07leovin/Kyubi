import type { ReactNode } from 'react';
import { FaultBanner, faultKeys, faultsDismissed } from '../components/FaultBanner';
import { usePreferences } from '../components/Preferences';
import { useAttention } from './Faults';

/**
 * The fault banner Home and Site show (design skill, banners): open faults, most severe first,
 * until they end or this viewer closes them; a new fault, or a later stop of a closed one, shows
 * again. Null when nothing has stopped, or when Kyubi itself is not live (the frame's band says
 * that on every screen). Null until the held outputs are known too, so the banner never shows one
 * set of faults and then another. Closing hides only the banner: counts and Site stay.
 */
export function useFaultBanner(): ReactNode {
  const attention = useAttention();
  const { dismissedFaults, dismissFaults } = usePreferences();
  if (!attention.ready || attention.state.kind !== 'faults' || attention.state.faults.length === 0 || faultsDismissed(attention.state, dismissedFaults)) { return null; }
  const open = faultKeys(attention.state);
  return <FaultBanner state={attention.state} now={attention.now} onDismiss={() => { dismissFaults(open); }} />;
}
