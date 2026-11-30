import type { ReactNode } from 'react';
import { FaultBanner, faultSignature } from '../components/FaultBanner';
import { usePreferences } from '../components/Preferences';
import { useAttention } from './Faults';

/**
 * The fault banner Home and Site show (design skill, banners): open faults, most severe first,
 * until they end or this viewer closes it; a changed fault shows again. Null when nothing has
 * stopped, or when Kyubi itself is not live (the frame's band says that on every screen). Null
 * until the held outputs are known too, so the banner never shows one set of faults and then another.
 */
export function useFaultBanner(): ReactNode {
  const attention = useAttention();
  const { dismissedFault, dismissFault } = usePreferences();
  const signature = faultSignature(attention.state);
  if (!attention.ready || attention.state.kind !== 'faults' || signature === null || signature === dismissedFault) { return null; }
  return <FaultBanner state={attention.state} now={attention.now} onDismiss={() => { dismissFault(signature); }} />;
}
