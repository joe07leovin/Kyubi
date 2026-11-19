export function NumberedList({ items }: { readonly items: readonly string[] }) {
  return <ol className="numbered-list">{items.map((item) => <li key={item}>{item}</li>)}</ol>;
}
