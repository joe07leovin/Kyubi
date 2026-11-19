/** What is missing and how to fix it, in plain words; never a placeholder value. */
export function EmptyState({ text }: { readonly text: string }) {
  return <p className="empty">{text}</p>;
}
