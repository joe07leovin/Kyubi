// The engine counts text in UTF-8 bytes; the page in UTF-16 units. One conversion, both ways.
const encoder = new TextEncoder();

/** The string index at UTF-8 byte `offset` of `text` (clamped). */
export function indexOfByte(text: string, offset: number): number {
  let bytes = 0;
  let index = 0;
  for (const char of text) {
    if (bytes >= offset) { return index; }
    bytes += encoder.encode(char).length;
    index += char.length;
  }
  return text.length;
}

/** The UTF-8 byte offset of string index `index` of `text`. */
export function byteOfIndex(text: string, index: number): number {
  return encoder.encode(text.slice(0, index)).length;
}
