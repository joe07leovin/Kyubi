// A minimal Sparkplug B payload encoder for the end-to-end walk (protobuf by hand, no library):
// Payload { timestamp=1, metrics=2, seq=3 }, Metric { name=1, alias=2, timestamp=3, datatype=4,
// long_value=11 (UInt64/Int64), double_value=13 (Double) }. Test data only.

function varint(n) {
  const out = [];
  let v = BigInt(n);
  do {
    let byte = Number(v & 0x7fn);
    v >>= 7n;
    if (v > 0n) byte |= 0x80;
    out.push(byte);
  } while (v > 0n);
  return out;
}
const key = (field, wire) => varint((field << 3) | wire);
const bytesField = (field, bytes) => [...key(field, 2), ...varint(bytes.length), ...bytes];
const intField = (field, value) => [...key(field, 0), ...varint(value)];
function doubleField(field, value) {
  const b = Buffer.alloc(8);
  b.writeDoubleLE(value);
  return [...key(field, 1), ...b];
}

/** datatype: 8 = UInt64, 10 = Double (Sparkplug B data types). */
function metric({ name, alias, datatype, value }, timestamp) {
  const out = [];
  if (name !== undefined) out.push(...bytesField(1, [...Buffer.from(name, 'utf8')]));
  if (alias !== undefined) out.push(...intField(2, alias));
  out.push(...intField(3, timestamp));
  out.push(...intField(4, datatype));
  if (datatype === 10) out.push(...doubleField(13, value));
  else out.push(...intField(11, value));
  return out;
}

export function sparkplugPayload({ seq, metrics, timestamp = Date.now() }) {
  const out = [...intField(1, timestamp)];
  for (const m of metrics) out.push(...bytesField(2, metric(m, timestamp)));
  out.push(...intField(3, seq));
  return Buffer.from(out);
}
