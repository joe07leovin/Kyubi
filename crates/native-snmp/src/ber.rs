//! Minimal bounded BER/SMIv2 codec from RFC 1157, RFC 1905/3416 and RFC 2578.
use kyubi_core::adapter_source::SourceFailure as E;
use kyubi_plant_source::config;
pub fn tlv(tag: u8, value: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    if value.len() < 128 {
        out.push(value.len() as u8);
    } else {
        let bytes = value.len().to_be_bytes();
        let start = bytes
            .iter()
            .position(|b| *b != 0)
            .unwrap_or(bytes.len() - 1);
        out.push(0x80 | (bytes.len() - start) as u8);
        out.extend(&bytes[start..]);
    }
    out.extend(value);
    out
}
pub fn take<'a>(input: &mut &'a [u8]) -> Result<(u8, &'a [u8]), E> {
    if input.len() < 2 {
        return Err(E::Configuration);
    }
    let tag = input[0];
    let first = input[1];
    *input = &input[2..];
    let len = if first & 0x80 == 0 {
        usize::from(first)
    } else {
        let n = usize::from(first & 127);
        if n == 0 || n > std::mem::size_of::<usize>() || input.len() < n {
            return Err(E::Configuration);
        }
        let mut len = 0usize;
        for b in &input[..n] {
            len = len
                .checked_mul(256)
                .and_then(|v| v.checked_add(usize::from(*b)))
                .ok_or(E::Budget)?;
        }
        *input = &input[n..];
        len
    };
    if input.len() < len {
        return Err(E::Configuration);
    }
    let (value, rest) = input.split_at(len);
    *input = rest;
    Ok((tag, value))
}
pub fn typed<'a>(input: &mut &'a [u8], tag: u8) -> Result<&'a [u8], E> {
    let (t, v) = take(input)?;
    if t != tag {
        return Err(E::Configuration);
    }
    Ok(v)
}
pub fn signed(bytes: &[u8]) -> Result<i64, E> {
    if bytes.is_empty() || bytes.len() > 8 {
        return Err(E::Configuration);
    }
    let mut value = if bytes[0] & 128 != 0 { -1i64 } else { 0 };
    for b in bytes {
        value = (value << 8) | i64::from(*b);
    }
    Ok(value)
}
pub fn unsigned(bytes: &[u8]) -> Result<u64, E> {
    let bytes = if bytes.first() == Some(&0) && bytes.len() == 9 {
        &bytes[1..]
    } else {
        bytes
    };
    if bytes.is_empty() || bytes.len() > 8 {
        return Err(E::Configuration);
    }
    Ok(bytes.iter().fold(0, |n, b| (n << 8) | u64::from(*b)))
}
pub fn integer(value: i32) -> Vec<u8> {
    let b = value.to_be_bytes();
    let mut start = 0;
    while start < 3
        && ((b[start] == 0 && b[start + 1] & 128 == 0)
            || (b[start] == 255 && b[start + 1] & 128 != 0))
    {
        start += 1;
    }
    tlv(2, &b[start..])
}
pub fn arcs(text: &str) -> Result<Vec<u32>, E> {
    let arcs = text
        .split('.')
        .map(str::parse)
        .collect::<Result<Vec<u32>, _>>()
        .map_err(config)?;
    if arcs.len() < 2 || arcs.len() > 128 || arcs[0] > 2 || (arcs[0] < 2 && arcs[1] > 39) {
        return Err(E::Configuration);
    }
    Ok(arcs)
}
fn base128(value: u32, out: &mut Vec<u8>) {
    let mut bytes = [0u8; 5];
    let mut at = 4;
    bytes[at] = (value & 127) as u8;
    let mut value = value >> 7;
    while value != 0 {
        at -= 1;
        bytes[at] = ((value & 127) as u8) | 128;
        value >>= 7;
    }
    out.extend(&bytes[at..]);
}
pub fn oid(text: &str) -> Result<Vec<u8>, E> {
    let a = arcs(text)?;
    let mut bytes = vec![];
    base128(
        a[0].checked_mul(40)
            .and_then(|v| v.checked_add(a[1]))
            .ok_or(E::Configuration)?,
        &mut bytes,
    );
    for arc in &a[2..] {
        base128(*arc, &mut bytes);
    }
    Ok(tlv(6, &bytes))
}
pub fn decode_oid(bytes: &[u8]) -> Result<String, E> {
    let mut result = vec![];
    let mut current = 0u32;
    let mut ended = true;
    for b in bytes {
        ended = b & 128 == 0;
        current = current
            .checked_mul(128)
            .and_then(|v| v.checked_add(u32::from(b & 127)))
            .ok_or(E::Configuration)?;
        if ended {
            result.push(current);
            current = 0;
        }
    }
    if !ended || result.is_empty() || result.len() > 127 {
        return Err(E::Configuration);
    }
    let first = result.remove(0);
    let a = (first / 40).min(2);
    let mut parts = vec![a, first - a * 40];
    parts.extend(result);
    Ok(parts
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("."))
}
pub fn request(community: &[u8], id: i32, next: bool, points: &[String]) -> Result<Vec<u8>, E> {
    request_version(community, id, next, points, crate::protocol()?.wire_version)
}
fn request_version(
    community: &[u8],
    id: i32,
    next: bool,
    points: &[String],
    version: i32,
) -> Result<Vec<u8>, E> {
    let mut bindings = vec![];
    for point in points {
        let mut b = oid(point)?;
        b.extend(tlv(5, &[]));
        bindings.extend(tlv(0x30, &b));
    }
    let mut pdu = integer(id);
    pdu.extend(integer(0));
    pdu.extend(integer(0));
    pdu.extend(tlv(0x30, &bindings));
    let mut message = integer(version);
    message.extend(tlv(4, community));
    message.extend(tlv(if next { 0xa1 } else { 0xa0 }, &pdu));
    Ok(tlv(0x30, &message))
}
pub fn response(
    bytes: &[u8],
    community: &[u8],
    id: i32,
) -> Result<Vec<(String, serde_json::Value)>, E> {
    let mut input = bytes;
    let mut msg = typed(&mut input, 0x30)?;
    if !input.is_empty()
        || signed(typed(&mut msg, 2)?)? != i64::from(crate::protocol()?.wire_version)
        || typed(&mut msg, 4)? != community
    {
        return Err(E::Configuration);
    }
    let mut pdu = typed(&mut msg, 0xa2)?;
    if !msg.is_empty()
        || signed(typed(&mut pdu, 2)?)? != i64::from(id)
        || signed(typed(&mut pdu, 2)?)? != 0
        || signed(typed(&mut pdu, 2)?)? != 0
    {
        return Err(E::Disconnected);
    }
    let mut bindings = typed(&mut pdu, 0x30)?;
    if !pdu.is_empty() {
        return Err(E::Configuration);
    }
    let mut out = vec![];
    while !bindings.is_empty() {
        let mut binding = typed(&mut bindings, 0x30)?;
        let oid = decode_oid(typed(&mut binding, 6)?)?;
        let (tag, value) = take(&mut binding)?;
        if !binding.is_empty() {
            return Err(E::Configuration);
        }
        let payload = match tag {
            2 => serde_json::json!({"type":"integer","value":signed(value)?}),
            0x41..=0x43 | 0x46 => serde_json::json!({"type":tag,"value":unsigned(value)?}),
            4 | 0x40 | 0x44 => {
                serde_json::json!({"type":tag,"value_hex":kyubi_plant_source::hex(value)})
            }
            6 => serde_json::json!({"type":"oid","value":decode_oid(value)?}),
            5 if value.is_empty() => serde_json::json!({"type":"null","value":null}),
            0x80..=0x82 => serde_json::json!({"exception":tag}),
            _ => return Err(E::Unsupported),
        };
        out.push((oid, payload));
    }
    Ok(out)
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn oid_base128_and_long_second_arc_round_trip() {
        for oidstr in ["1.3.6.1.2.1.1.3.0", "2.999.4000000000.1"] {
            let encoded = oid(oidstr).unwrap();
            let mut b = encoded.as_slice();
            assert_eq!(decode_oid(typed(&mut b, 6).unwrap()).unwrap(), oidstr);
        }
        assert!(arcs("1.40.1").is_err());
    }
    #[test]
    fn ber_refuses_indefinite_truncated_and_overflow_lengths() {
        for b in [
            &[0x30, 0x80][..],
            &[0x30, 0x82, 1][..],
            &[0x30, 0xff][..],
            &[0x30, 2, 0][..],
        ] {
            assert!(take(&mut &b[..]).is_err());
        }
        assert_eq!(signed(&[0xff]).unwrap(), -1);
        assert_eq!(
            unsigned(&[0, 255, 255, 255, 255, 255, 255, 255, 255]).unwrap(),
            u64::MAX
        );
    }
    #[test]
    fn requests_only_get_or_getnext_and_keep_correlation() {
        for next in [false, true] {
            let bytes = request(b"fixture", 9, next, &["1.3.6.1.2.1.1.3.0".into()]).unwrap();
            let mut b = bytes.as_slice();
            let mut m = typed(&mut b, 0x30).unwrap();
            assert_eq!(signed(typed(&mut m, 2).unwrap()).unwrap(), 1);
            assert_eq!(typed(&mut m, 4).unwrap(), b"fixture");
            assert_eq!(take(&mut m).unwrap().0, if next { 0xa1 } else { 0xa0 });
        }
    }
    #[test]
    fn the_community_wire_version_is_encoded_from_profile_data() {
        let profile = crate::Protocol::parse(
            r#"public_reference="https://example.test/community"
name="fixture-version"
wire_version=0
security="community"
"#,
        )
        .unwrap();
        let bytes = request_version(
            b"fixture",
            1,
            false,
            &["1.3.6.1.2.1.1.3.0".into()],
            profile.wire_version,
        )
        .unwrap();
        let mut input = bytes.as_slice();
        let mut message = typed(&mut input, 0x30).unwrap();
        assert_eq!(signed(typed(&mut message, 2).unwrap()).unwrap(), 0);
        assert!(
            crate::Protocol::parse(
                r#"public_reference="facts"
name="unsupported"
wire_version=3
security="usm"
"#
            )
            .is_err()
        );
    }
}
