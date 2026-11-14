//! DNP3 link/transport/application READ subset from publicly described IEEE 1815 framing.
use kyubi_core::adapter_source::SourceFailure as E;
use kyubi_plant_source::config;
pub fn crc(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for b in bytes {
        crc ^= u16::from(*b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xa6bc
            } else {
                crc >> 1
            };
        }
    }
    !crc
}
pub fn frame(source: u16, destination: u16, payload: &[u8]) -> Result<Vec<u8>, E> {
    if payload.len() > 250 {
        return Err(E::Budget);
    }
    let mut out = vec![5, 0x64, (payload.len() + 5) as u8, 0xc4];
    out.extend(destination.to_le_bytes());
    out.extend(source.to_le_bytes());
    out.extend(crc(&out).to_le_bytes());
    for chunk in payload.chunks(16) {
        out.extend(chunk);
        out.extend(crc(chunk).to_le_bytes());
    }
    Ok(out)
}
pub fn header(header: &[u8], source: u16, destination: u16) -> Result<usize, E> {
    if header.len() != 10
        || header[..2] != [5, 0x64]
        || header[2] < 5
        || u16::from_le_bytes([header[8], header[9]]) != crc(&header[..8])
        || u16::from_le_bytes([header[4], header[5]]) != source
        || u16::from_le_bytes([header[6], header[7]]) != destination
    {
        return Err(E::Disconnected);
    }
    if header[3] & 0x40 == 0 || header[3] & 0x80 != 0 || header[3] & 15 != 4 {
        return Err(E::Unsupported);
    }
    Ok(usize::from(header[2] - 5))
}
pub fn blocks(bytes: &[u8], n: usize) -> Result<Vec<u8>, E> {
    let mut out = vec![];
    let mut at = 0;
    while out.len() < n {
        let len = (n - out.len()).min(16);
        let end = at + len;
        if bytes.len() < end + 2
            || u16::from_le_bytes([bytes[end], bytes[end + 1]]) != crc(&bytes[at..end])
        {
            return Err(E::Disconnected);
        }
        out.extend(&bytes[at..end]);
        at = end + 2;
    }
    if at != bytes.len() {
        return Err(E::Configuration);
    }
    Ok(out)
}
#[derive(Debug, Clone)]
pub struct Value {
    pub address: String,
    pub group: u8,
    pub variation: u8,
    pub flags: u8,
    pub value: serde_json::Value,
    pub raw: Vec<u8>,
    pub time: Option<i64>,
}
fn read<'a>(b: &mut &'a [u8], n: usize) -> Result<&'a [u8], E> {
    if b.len() < n {
        return Err(E::Configuration);
    }
    let v = &b[..n];
    *b = &b[n..];
    Ok(v)
}
fn index(b: &mut &[u8], n: usize) -> Result<u32, E> {
    let mut out = [0; 4];
    out[..n].copy_from_slice(read(b, n)?);
    Ok(u32::from_le_bytes(out))
}
pub fn objects(b: &[u8], maximum: usize) -> Result<Vec<Value>, E> {
    objects_with(b, maximum, &crate::object_table()?)
}
fn objects_with(mut b: &[u8], maximum: usize, table: &crate::Objects) -> Result<Vec<Value>, E> {
    let mut out = vec![];
    while !b.is_empty() {
        let h = read(&mut b, 3)?;
        let (g, v, q) = (h[0], h[1], h[2]);
        let spec = table
            .object
            .iter()
            .find(|o| o.group == g && o.variation == v)
            .ok_or(E::Unsupported)?;
        let (length, time) = (spec.bytes, spec.time);
        let (prefix, start, count) = match q {
            0 => {
                let start = index(&mut b, 1)?;
                let end = index(&mut b, 1)?;
                (
                    0,
                    start,
                    end.checked_sub(start)
                        .and_then(|n| n.checked_add(1))
                        .ok_or(E::Configuration)?,
                )
            }
            1 => {
                let start = index(&mut b, 2)?;
                let end = index(&mut b, 2)?;
                (
                    0,
                    start,
                    end.checked_sub(start)
                        .and_then(|n| n.checked_add(1))
                        .ok_or(E::Configuration)?,
                )
            }
            7 => (0, 0, index(&mut b, 1)?),
            8 => (0, 0, index(&mut b, 2)?),
            0x17 => (1, 0, index(&mut b, 1)?),
            0x28 => (2, 0, index(&mut b, 2)?),
            _ => return Err(E::Unsupported),
        };
        if usize::try_from(count)
            .map_err(config)?
            .saturating_add(out.len())
            > maximum
        {
            return Err(E::Budget);
        }
        for offset in 0..count {
            let number = if prefix == 0 {
                start.checked_add(offset).ok_or(E::Configuration)?
            } else {
                index(&mut b, prefix)?
            };
            let bytes = read(&mut b, length)?;
            let flags = bytes[0];
            let data = &bytes[1..if time { length - 6 } else { length }];
            let address = format!("{}:{number}", spec.kind);
            let value = if spec.coding == crate::Coding::FlagBool {
                serde_json::json!(flags & 128 != 0)
            } else if spec.coding == crate::Coding::Unsigned {
                let mut value = [0; 8];
                value[..data.len()].copy_from_slice(data);
                serde_json::json!(u64::from_le_bytes(value))
            } else if spec.coding == crate::Coding::Float32 {
                let f = f32::from_le_bytes(data.try_into().map_err(config)?);
                if f.is_finite() {
                    serde_json::json!(f)
                } else {
                    serde_json::json!({"non_finite_hex":kyubi_plant_source::hex(data)})
                }
            } else if spec.coding == crate::Coding::Float64 {
                let f = f64::from_le_bytes(data.try_into().map_err(config)?);
                if f.is_finite() {
                    serde_json::json!(f)
                } else {
                    serde_json::json!({"non_finite_hex":kyubi_plant_source::hex(data)})
                }
            } else {
                let mut value = if data.last().is_some_and(|b| b & 128 != 0) {
                    [255; 8]
                } else {
                    [0; 8]
                };
                value[..data.len()].copy_from_slice(data);
                serde_json::json!(i64::from_le_bytes(value))
            };
            let time = if time {
                let mut t = [0; 8];
                t[..6].copy_from_slice(&bytes[length - 6..]);
                Some(i64::from_le_bytes(t))
            } else {
                None
            };
            out.push(Value {
                address,
                group: g,
                variation: v,
                flags,
                value,
                raw: bytes.to_vec(),
                time,
            });
        }
    }
    Ok(out)
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn crc_matches_standard_check_and_wire_damage_is_refused() {
        assert_eq!(crc(b"123456789"), 0xea82);
        let f = frame(1, 10, &[0xc0, 0xc0, 1, 60, 1, 6]).unwrap();
        assert_eq!(&f[..2], &[5, 0x64]);
        assert_ne!(crc(&f[..8]), 0);
        assert!(blocks(&[1, 2, 0, 0], 2).is_err());
    }
    #[test]
    fn timestamp_and_flags_are_exact() {
        let mut b = vec![2, 2, 0x17, 1, 7, 0x81];
        b.extend(&[1, 2, 3, 4, 5, 6]);
        let row = objects(&b, 10).unwrap().remove(0);
        assert_eq!(row.address, "binary:7");
        assert_eq!(row.flags, 0x81);
        assert_eq!(row.time, Some(0x060504030201));
        assert_eq!(row.value, true);
    }
    #[test]
    fn unknown_variation_and_truncation_are_not_silently_skipped() {
        assert!(objects(&[2, 3, 7, 1, 0], 10).is_err());
        assert!(objects(&[30, 1, 7, 1, 1], 10).is_err());
    }
    #[test]
    fn another_kind_and_group_are_data_over_an_existing_primitive() {
        let table = crate::Objects::parse(
            r#"public_reference="https://example.test/facts"
[[object]]
group=21
variation=2
bytes=3
time=false
coding="unsigned"
kind="frozen_counter"
"#,
        )
        .unwrap();
        assert!(table.kind("frozen_counter"));
        let rows = objects_with(&[21, 2, 0x17, 1, 9, 1, 0x34, 0x12], 1, &table).unwrap();
        assert_eq!(rows[0].address, "frozen_counter:9");
        assert_eq!(rows[0].value, 4660);
        assert_eq!(rows[0].raw, [1, 0x34, 0x12]);
        assert_eq!(rows[0].time, None);
        assert!(
            crate::Objects::parse(
                r#"public_reference="facts"
[[object]]
group=21
variation=1
bytes=2
time=true
coding="unsigned"
kind="bad"
"#
            )
            .is_err()
        );
    }
}
