import { en } from '../strings/en';
import type { Fault } from '../lib/notifications';
import { DismissButton } from './DismissButton';
import { tone } from './State';

export function FaultToast({ fault, onDismiss }: { readonly fault: Fault; readonly onDismiss: () => void }) {
  return <div className="notification-toast" {...tone('fault')}>
    <p role="status"><strong>{en.notifications.newFault}</strong>{en.r3.colon}{fault.name}</p>
    <DismissButton label={en.notifications.dismissToast} onClick={onDismiss} />
    <a href={fault.action.href} onClick={onDismiss}>{fault.action.label}</a>
  </div>;
}
