//! BACnet/IP Annex J BVLL, local NPDU and unsegmented read services.
use kyubi_adapter_contract::adapter_source::SourceFailure as E;
use kyubi_plant_source::config;
#[derive(Clone, Debug)]
pub struct Tag {
    pub number: u8,
    pub context: bool,
    pub value: Vec<u8>,
    pub boundary: u8,
}
pub fn take(input: &mut &[u8]) -> Result<Tag, E> {
    let h = *input.first().ok_or(E::Configuration)?;
    *input = &input[1..];
    let mut number = h >> 4;
    if number == 15 {
        number = *input.first().ok_or(E::Configuration)?;
        *input = &input[1..];
    }
    let context = h & 8 != 0;
    let lvt = h & 7;
    if context && lvt >= 6 {
        return Ok(Tag {
            number,
            context,
            value: vec![],
            boundary: lvt,
        });
    }
    if !context && number == 1 {
        return Ok(Tag {
            number,
            context,
            value: vec![lvt],
            boundary: 0,
        });
    }
    let length = if lvt < 5 {
        usize::from(lvt)
    } else {
        let n = *input.first().ok_or(E::Configuration)?;
        *input = &input[1..];
        match n {
            254 => {
                if input.len() < 2 {
                    return Err(E::Configuration);
                }
                let n = usize::from(u16::from_be_bytes([input[0], input[1]]));
                *input = &input[2..];
                n
            }
            255 => {
                if input.len() < 4 {
                    return Err(E::Configuration);
                }
                let n = usize::try_from(u32::from_be_bytes(input[..4].try_into().map_err(config)?))
                    .map_err(config)?;
                *input = &input[4..];
                n
            }
            n => usize::from(n),
        }
    };
    if length > input.len() {
        return Err(E::Configuration);
    }
    let value = input[..length].to_vec();
    *input = &input[length..];
    Ok(Tag {
        number,
        context,
        value,
        boundary: 0,
    })
}
pub fn uint(value: u32) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    bytes[bytes.iter().position(|b| *b != 0).unwrap_or(3)..].to_vec()
}
pub fn number(tag: &Tag) -> Result<u32, E> {
    if tag.boundary != 0 || tag.value.is_empty() || tag.value.len() > 4 {
        return Err(E::Configuration);
    }
    Ok(tag.value.iter().fold(0, |n, b| (n << 8) | u32::from(*b)))
}
pub fn ctx(n: u8, value: &[u8]) -> Vec<u8> {
    let mut b = vec![(n << 4) | 8 | value.len() as u8];
    b.extend(value);
    b
}
pub fn object(kind: u32, instance: u32) -> Result<u32, E> {
    if kind > 1023 || instance > 0x3fffff {
        return Err(E::Configuration);
    }
    Ok((kind << 22) | instance)
}
pub fn point(value: &str) -> Result<(u32, u32), E> {
    let p = value.split(':').collect::<Vec<_>>();
    if p.len() != 3 {
        return Err(E::Configuration);
    }
    let kind = match p[0].parse::<u32>() {
        Ok(code) => code,
        Err(_) => *crate::objects()?
            .object_type
            .get(p[0])
            .ok_or(E::Configuration)?,
    };
    Ok((
        object(kind, p[1].parse().map_err(config)?)?,
        p[2].parse().map_err(config)?,
    ))
}
pub fn packet(apdu: &[u8], reply: bool) -> Result<Vec<u8>, E> {
    let mut out = vec![0x81, 0x0a];
    out.extend(u16::try_from(apdu.len() + 6).map_err(config)?.to_be_bytes());
    out.extend([1, if reply { 4 } else { 0 }]);
    out.extend(apdu);
    Ok(out)
}
pub fn apdu(packet: &[u8]) -> Result<&[u8], E> {
    if packet.len() < 7
        || packet[..2] != [0x81, 0x0a]
        || usize::from(u16::from_be_bytes([packet[2], packet[3]])) != packet.len()
        || packet[4] != 1
        || packet[5] & 0xf8 != 0
    {
        return Err(E::Configuration);
    }
    Ok(&packet[6..])
}
pub fn iam(packet: &[u8]) -> Result<u32, E> {
    let mut b = apdu(packet)?;
    if b.len() < 2 || b[..2] != [0x10, 0] {
        return Err(E::Configuration);
    }
    b = &b[2..];
    let id = take(&mut b)?;
    let object = number(&id)?;
    if id.context || id.number != 12 || object >> 22 != 8 {
        return Err(E::Configuration);
    }
    let max = take(&mut b)?;
    let segmentation = take(&mut b)?;
    let vendor = take(&mut b)?;
    if max.number != 2 || segmentation.number != 9 || vendor.number != 2 || !b.is_empty() {
        return Err(E::Configuration);
    }
    Ok(object)
}
pub fn rp(invoke: u8, obj: u32, property: u32, index: Option<u32>) -> Result<Vec<u8>, E> {
    let mut apdu = vec![0, 5, invoke, 12];
    apdu.extend(ctx(0, &obj.to_be_bytes()));
    apdu.extend(ctx(1, &uint(property)));
    if let Some(i) = index {
        apdu.extend(ctx(2, &uint(i)));
    }
    packet(&apdu, true)
}
pub fn rpm(invoke: u8, obj: u32, properties: &[u32]) -> Result<Vec<u8>, E> {
    let mut apdu = vec![0, 5, invoke, 14];
    apdu.extend(ctx(0, &obj.to_be_bytes()));
    apdu.push(0x1e);
    for property in properties {
        apdu.extend(ctx(0, &uint(*property)));
    }
    apdu.push(0x1f);
    packet(&apdu, true)
}
pub(crate) fn expect(input: &mut &[u8], number: u8, boundary: u8) -> Result<Tag, E> {
    let tag = take(input)?;
    if !tag.context || tag.number != number || tag.boundary != boundary {
        return Err(E::Configuration);
    }
    Ok(tag)
}
pub(crate) fn values(input: &mut &[u8], closing: u8) -> Result<Vec<Tag>, E> {
    let mut values = vec![];
    loop {
        let tag = take(input)?;
        if tag.context && tag.number == closing && tag.boundary == 7 {
            break;
        }
        if tag.context || tag.boundary != 0 {
            return Err(E::Unsupported);
        }
        values.push(tag);
    }
    Ok(values)
}
pub fn rp_reply(
    packet: &[u8],
    invoke: u8,
    obj: u32,
    property: u32,
    index: Option<u32>,
) -> Result<Option<Vec<Tag>>, E> {
    let mut b = apdu(packet)?;
    if b.len() < 3 || b[1] != invoke || b[2] != 12 {
        return Err(E::Configuration);
    }
    if b[0] == 0x50 {
        return Ok(None);
    }
    if b[0] != 0x30 {
        return Err(E::Unsupported);
    }
    b = &b[3..];
    if number(&expect(&mut b, 0, 0)?)? != obj || number(&expect(&mut b, 1, 0)?)? != property {
        return Err(E::Configuration);
    }
    if let Some(index) = index
        && number(&expect(&mut b, 2, 0)?)? != index
    {
        return Err(E::Configuration);
    }
    expect(&mut b, 3, 6)?;
    let result = values(&mut b, 3)?;
    if !b.is_empty() {
        return Err(E::Configuration);
    }
    Ok(Some(result))
}
pub fn rpm_reply(
    packet: &[u8],
    invoke: u8,
    obj: u32,
) -> Result<std::collections::BTreeMap<u32, Option<Vec<Tag>>>, E> {
    let mut b = apdu(packet)?;
    if b.len() < 3 || b[..3] != [0x30, invoke, 14] {
        return Err(E::Unsupported);
    }
    b = &b[3..];
    if number(&expect(&mut b, 0, 0)?)? != obj {
        return Err(E::Configuration);
    }
    expect(&mut b, 1, 6)?;
    let mut out = std::collections::BTreeMap::new();
    loop {
        let tag = take(&mut b)?;
        if tag.context && tag.number == 1 && tag.boundary == 7 {
            break;
        }
        if !tag.context || tag.number != 2 || tag.boundary != 0 {
            return Err(E::Configuration);
        }
        let property = number(&tag)?;
        let open = take(&mut b)?;
        if !open.context || open.boundary != 6 || !matches!(open.number, 4 | 5) {
            return Err(E::Configuration);
        }
        let value = values(&mut b, open.number)?;
        if out
            .insert(property, if open.number == 4 { Some(value) } else { None })
            .is_some()
        {
            return Err(E::Configuration);
        }
    }
    if !b.is_empty() {
        return Err(E::Configuration);
    }
    Ok(out)
}
pub fn data(tag: &Tag) -> Result<serde_json::Value, E> {
    let value = match tag.number {
        0 if tag.value.is_empty() => serde_json::Value::Null,
        1 => serde_json::json!(tag.value == [1]),
        2 | 9 | 12 => serde_json::json!(number(tag)?),
        3 => {
            if tag.value.is_empty() || tag.value.len() > 4 {
                return Err(E::Configuration);
            }
            let mut b = if tag.value[0] & 128 != 0 {
                [255; 4]
            } else {
                [0; 4]
            };
            b[4 - tag.value.len()..].copy_from_slice(&tag.value);
            serde_json::json!(i32::from_be_bytes(b))
        }
        4 if tag.value.len() == 4 => {
            let f = f32::from_be_bytes(tag.value.as_slice().try_into().map_err(config)?);
            if f.is_finite() {
                serde_json::json!(f)
            } else {
                serde_json::Value::Null
            }
        }
        _ => serde_json::json!({"raw_hex":kyubi_plant_source::hex(&tag.value)}),
    };
    Ok(
        serde_json::json!({"application_tag":tag.number,"value":value,"wire_hex":kyubi_plant_source::hex(&tag.value)}),
    )
}
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn only_who_is_and_read_services_are_encoded() {
        let a = rp(7, object(0, 1).unwrap(), 85, None).unwrap();
        assert_eq!(apdu(&a).unwrap()[3], 12);
        assert_eq!(apdu(&rpm(8, 1, &[85, 111]).unwrap()).unwrap()[3], 14);
        assert!(point("1024:0:85").is_err());
    }
    #[test]
    fn primitive_flags_object_ids_and_lengths_are_checked() {
        let mut raw = &[0xc4, 2, 0, 0, 3][..];
        assert_eq!(
            number(&take(&mut raw).unwrap()).unwrap(),
            object(8, 3).unwrap()
        );
        assert!(take(&mut &[0x45, 254, 0][..]).is_err());
        assert!(apdu(&[0x81, 0x0a, 0, 10, 1, 0, 0]).is_err());
    }
    #[test]
    fn object_aliases_and_discovery_types_come_from_data() {
        assert_eq!(
            point("analog_input:7:85").unwrap(),
            point("0:7:85").unwrap()
        );
        let text = include_str!("../../../connectors/native-bacnet/objects.toml").to_owned()
            + "\nsite_object=512\n";
        let table = crate::Objects::parse(&text).unwrap();
        assert!(table.contains(512));
        assert_eq!(table.object_type["site_object"], 512);
        assert!(
            crate::Objects::parse(&text.replace("site_object=512", "site_object=1024")).is_err()
        );
        assert!(crate::Objects::parse(&text.replace("site_object=512", "site_object=0")).is_err());
    }
}
