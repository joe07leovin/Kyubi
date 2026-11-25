// Truncate (docs/designs/kyubi-ui-components.md, owner 2026-11-23): every displayed value (a file
// name, a certificate subject, an address, a tag name, an id) is ONE line ending in an ellipsis;
// the whole text on hover (title); a screen reader reads the whole text (only the drawing is cut).
// Never wraps mid-word, never widens its box.
export function Truncate({ text, mono = false }: { readonly text: string; readonly mono?: boolean }) {
  return <span className={mono ? 'truncate mono' : 'truncate'} title={text}>{text}</span>;
}
