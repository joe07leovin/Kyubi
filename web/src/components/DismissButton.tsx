export function DismissButton({ label, onClick }: { readonly label: string; readonly onClick: () => void }) {
  return <button type="button" className="icon-button" aria-label={label} onClick={onClick}><svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" /></svg></button>;
}
