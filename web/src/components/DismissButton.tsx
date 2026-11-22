import { Icon } from './Icon';
export function DismissButton({ label, onClick }: { readonly label: string; readonly onClick: () => void }) {
  return <button type="button" className="icon-button" aria-label={label} onClick={onClick}><Icon name="close" /></button>;
}
