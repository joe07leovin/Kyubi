# native-influxdb: what it writes

Every record is written in the format the output's one `format` setting names (`influx-row@3`,
context/formats/influx-row.toml): the CLR writer builds a typed row and the line protocol's own
write side turns it into one line. The package only posts the lines; it renders no value.

- A reading is a point of the `readings` measurement: tags `point`, `point_id`, `machine` (from
  the confirmed plant model) and `contract`; the value in the field of its kind (`value_i64`,
  `value_u64`, `value_f64`, `value_bool`, `value_text`, `value_bytes` as base64), `value_kind`,
  `quality` (the class code), `unit`, both clocks, `messages`; the point's time is the device
  clock, else the receipt clock, in milliseconds.
- A gap is a point of `gaps`; a context set one of `context_sets` (the whole set as text, over
  InfluxDB's 64 KB string limit no value and a recorded loss). Every other record kind is declared
  not sent, with why, and shown so on "Will send".
- Every line carries the audit set: the sealed record's log genesis and position as tags (so a
  replayed record is the same point), its log name, hash, format and contract as text fields.
- What line protocol cannot carry (a line break or a trailing backslash in a tag, NaN) is refused
  or written as no value with a recorded loss, never rewritten.

An output saved before this version (`payload_shape`, `layout`) is carried once onto `format` as a
recorded upgrade; its old points (`kyubi_readings`, `kyubi_evidence`) stay in the bucket as they
are.
