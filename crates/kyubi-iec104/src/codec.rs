//! Wire constants and parser from IEC 60870-5-104/101 wire descriptions, not implementation code.
use kyubi_core::QualityClass;

pub(crate) const START: u8 = 0x68;
pub(crate) const CONTROL: usize = 4;
pub(crate) const MAX_APDU: usize = 255; // Start + length + at most 253 octets.
pub(crate) const MAX_BODY: usize = MAX_APDU - 2;
pub(crate) const SEQUENCE_MASK: u16 = 0x7fff;
pub(crate) const START_ACT: u8 = 0x07;
pub(crate) const START_CON: u8 = 0x0b;
pub(crate) const STOP_ACT: u8 = 0x13;
pub(crate) const STOP_CON: u8 = 0x23;
pub(crate) const TEST_ACT: u8 = 0x43;
pub(crate) const TEST_CON: u8 = 0x83;
pub(crate) const GI: u8 = 100;
pub(crate) const COT_TEST_FLAG: u8 = 0x80;
pub(crate) const INTERROGATED: u8 = 20;
pub(crate) const ACTIVATION: u8 = 6;
pub(crate) const ACTIVATION_CON: u8 = 7;
pub(crate) const ACTIVATION_END: u8 = 10;
pub(crate) const IOA_MAX: u32 = 0x00ff_ffff;
const ASDU_HEADER: usize = 6;
const IOA_BYTES: usize = 3;
const CP56_BYTES: usize = 7;
const IV: u8 = 0x80;
const QUESTIONABLE: u8 = 0x71; // NT, SB, BL, OV (not value bits).

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Frame {
    U(u8),
    S(u16),
    I {
        send: u16,
        receive: u16,
        asdu: Vec<u8>,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("invalid IEC 104 frame")]
pub(crate) struct Invalid;
impl Frame {
    pub fn encode(&self) -> Result<Vec<u8>, Invalid> {
        let mut body = match self {
            Self::U(code)
                if matches!(
                    *code,
                    START_ACT | START_CON | STOP_ACT | STOP_CON | TEST_ACT | TEST_CON
                ) =>
            {
                vec![*code, 0, 0, 0]
            }
            Self::S(n) if *n <= SEQUENCE_MASK => {
                let r = (n << 1).to_le_bytes();
                vec![1, 0, r[0], r[1]]
            }
            Self::I {
                send,
                receive,
                asdu,
            } if *send <= SEQUENCE_MASK && *receive <= SEQUENCE_MASK && !asdu.is_empty() => {
                let mut b = Vec::from((send << 1).to_le_bytes());
                b.extend((receive << 1).to_le_bytes());
                b.extend(asdu);
                b
            }
            _ => return Err(Invalid),
        };
        if body.len() > MAX_BODY {
            return Err(Invalid);
        }
        let mut wire = vec![START, body.len() as u8];
        wire.append(&mut body);
        Ok(wire)
    }
    pub fn decode(body: &[u8]) -> Result<Self, Invalid> {
        if !(CONTROL..=MAX_BODY).contains(&body.len()) {
            return Err(Invalid);
        }
        let receive = u16::from_le_bytes([body[2], body[3]]) >> 1;
        if body[2] & 1 != 0 {
            return Err(Invalid);
        }
        if body[0] & 1 == 0 {
            if body.len() == CONTROL {
                return Err(Invalid);
            }
            Ok(Self::I {
                send: u16::from_le_bytes([body[0], body[1]]) >> 1,
                receive,
                asdu: body[CONTROL..].to_vec(),
            })
        } else if body[0] == 1 && body[1] == 0 && body.len() == CONTROL {
            Ok(Self::S(receive))
        } else if body.len() == CONTROL
            && body[1..] == [0, 0, 0]
            && matches!(
                body[0],
                START_ACT | START_CON | STOP_ACT | STOP_CON | TEST_ACT | TEST_CON
            )
        {
            Ok(Self::U(body[0]))
        } else {
            Err(Invalid)
        }
    }
}

/// Information-element width, timestamp flag and quality-octet offset.
pub(crate) fn layout(id: u8) -> Option<(usize, bool, usize)> {
    let (base, timed) = match id {
        1 | 3 | 5 | 7 | 9 | 11 | 13 | 15 => (id, false),
        30 => (1, true),
        31 => (3, true),
        32 => (5, true),
        33 => (7, true),
        34 => (9, true),
        35 => (11, true),
        36 => (13, true),
        37 => (15, true),
        _ => return None,
    };
    let width = match base {
        1 | 3 => 1,
        5 => 2,
        9 | 11 => 3,
        _ => 5,
    };
    Some((width, timed, width - 1))
}
pub(crate) fn interrogation(casdu: u16, cot: u8) -> Vec<u8> {
    let ca = casdu.to_le_bytes();
    vec![GI, 1, cot, 0, ca[0], ca[1], 0, 0, 0, INTERROGATED]
}

#[derive(Debug, Clone)]
pub(crate) struct Object {
    pub type_id: u8,
    pub casdu: u16,
    pub ioa: u32,
    pub payload: Vec<u8>,
    pub status: u8,
    pub quality: QualityClass,
    pub time: Option<i64>,
}
pub(crate) enum Asdu {
    Values {
        cot: u8,
        casdu: u16,
        objects: Vec<Object>,
    },
    Interrogation {
        casdu: u16,
        cot: u8,
    },
    Unknown {
        casdu: u16,
        ioas: Vec<u32>,
    },
}
// Even an undecoded information element keeps its object addresses. VSQ gives
// the count and whether only the first address is present; element contents
// remain opaque. Reject incomplete object boundaries instead of guessing IOAs.
fn unknown_ioas(bytes: &[u8]) -> Result<Vec<u32>, Invalid> {
    let count = usize::from(bytes[1] & 0x7f);
    if count == 0 {
        return Ok(Vec::new());
    }
    let body = &bytes[ASDU_HEADER..];
    let sequential = bytes[1] & 0x80 != 0;
    let stride = if sequential {
        if body.len() < IOA_BYTES || !(body.len() - IOA_BYTES).is_multiple_of(count) {
            return Err(Invalid);
        }
        0
    } else {
        if !body.len().is_multiple_of(count) || body.len() / count < IOA_BYTES {
            return Err(Invalid);
        }
        body.len() / count
    };
    let first = u32::from_le_bytes([body[0], body[1], body[2], 0]);
    (0..count)
        .map(|index| {
            if sequential {
                first
                    .checked_add(index as u32)
                    .filter(|v| *v <= IOA_MAX)
                    .ok_or(Invalid)
            } else {
                let start = index * stride;
                Ok(u32::from_le_bytes([
                    body[start],
                    body[start + 1],
                    body[start + 2],
                    0,
                ]))
            }
        })
        .collect()
}
pub(crate) fn asdu(bytes: &[u8], offset_minutes: i32) -> Result<Asdu, Invalid> {
    if bytes.len() < ASDU_HEADER {
        return Err(Invalid);
    }
    let id = bytes[0];
    let casdu = u16::from_le_bytes([bytes[4], bytes[5]]);
    let cot = bytes[2]; // Preserve flags for adapter-owned quality handling.
    if id == GI {
        if bytes.len() != 10
            || bytes[1] != 1
            || bytes[6..9] != [0, 0, 0]
            || bytes[9] != INTERROGATED
        {
            return Err(Invalid);
        }
        return Ok(Asdu::Interrogation { casdu, cot });
    }
    let Some((width, timed, quality_index)) = layout(id) else {
        return Ok(Asdu::Unknown {
            casdu,
            ioas: unknown_ioas(bytes)?,
        });
    };
    let count = usize::from(bytes[1] & 0x7f);
    let sequential = bytes[1] & 0x80 != 0;
    let stride = width + if timed { CP56_BYTES } else { 0 };
    if count == 0
        || bytes.len()
            != ASDU_HEADER
                + count * stride
                + if sequential {
                    IOA_BYTES
                } else {
                    count * IOA_BYTES
                }
    {
        return Err(Invalid);
    }
    let mut position = ASDU_HEADER;
    let mut ioa = 0;
    let mut objects = Vec::with_capacity(count);
    for index in 0..count {
        if !sequential || index == 0 {
            ioa =
                u32::from_le_bytes([bytes[position], bytes[position + 1], bytes[position + 2], 0]);
            position += IOA_BYTES;
        } else {
            ioa = ioa
                .checked_add(1)
                .filter(|v| *v <= IOA_MAX)
                .ok_or(Invalid)?;
        }
        let element = &bytes[position..position + stride];
        let status = element[quality_index];
        let mut quality = quality(id, status);
        let time = if timed {
            let time = cp56(&element[width..], offset_minutes)?;
            if time.is_none() && quality != QualityClass::Bad {
                quality = QualityClass::Uncertain;
            }
            time
        } else {
            None
        };
        // Type id + exact element (including raw flags, float bits and time).
        let mut payload = vec![id];
        payload.extend(element);
        objects.push(Object {
            type_id: id,
            casdu,
            ioa,
            payload,
            status,
            quality,
            time,
        });
        position += stride;
    }
    Ok(Asdu::Values {
        cot,
        casdu,
        objects,
    })
}
pub(crate) fn quality(id: u8, status: u8) -> QualityClass {
    if status & IV != 0 {
        QualityClass::Bad
    } else {
        // BCR has carry/adjusted bits, unlike QDS; sequence bits are not quality.
        let mask = if matches!(id, 15 | 37) {
            0x60
        } else if matches!(id, 1 | 3 | 30 | 31) {
            QUESTIONABLE & !1
        } else {
            QUESTIONABLE
        };
        if status & mask != 0 {
            QualityClass::Uncertain
        } else {
            QualityClass::Good
        }
    }
}
fn leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}
pub(crate) fn cp56(b: &[u8], offset_minutes: i32) -> Result<Option<i64>, Invalid> {
    if b.len() != CP56_BYTES {
        return Err(Invalid);
    }
    if b[2] & IV != 0 {
        return Ok(None);
    }
    let ms = i64::from(u16::from_le_bytes([b[0], b[1]]));
    let minute = i64::from(b[2] & 0x3f);
    let hour = i64::from(b[3] & 0x1f);
    let day = i64::from(b[4] & 0x1f);
    let month = i64::from(b[5] & 0x0f);
    let year = 2000 + i64::from(b[6] & 0x7f);
    let days = [
        31,
        if leap(year) { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if ms >= 60_000
        || minute >= 60
        || hour >= 24
        || !(1..=12).contains(&month)
        || day < 1
        || day > days[(month - 1) as usize]
        || year > 2099
    {
        return Err(Invalid);
    }
    // Gregorian civil date to Unix days; constants are calendar-format invariants.
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let unix_days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    Ok(Some(
        (unix_days * 86400 + hour * 3600 + minute * 60 - i64::from(offset_minutes) * 60) * 1000
            + ms,
    ))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use proptest::prelude::*;
    proptest! {
        #[test]
        fn i_roundtrip(s in 0u16..=SEQUENCE_MASK, r in 0u16..=SEQUENCE_MASK, a in prop::collection::vec(any::<u8>(),1..=MAX_BODY-CONTROL)) {
            let f = Frame::I{send:s,receive:r,asdu:a};
            prop_assert_eq!(Frame::decode(&f.encode().unwrap()[2..]).unwrap(), f);
        }
        #[test]
        fn s_roundtrip(r in 0u16..=SEQUENCE_MASK) {
            let f=Frame::S(r); prop_assert_eq!(Frame::decode(&f.encode().unwrap()[2..]).unwrap(),f);
        }
        #[test]
        fn arbitrary_asdu_never_panics(bytes in prop::collection::vec(any::<u8>(),0..=MAX_BODY)) { let _ = asdu(&bytes,0); }
        #[test]
        fn monitoring_elements_roundtrip(id in prop::sample::select(vec![1u8,3,5,7,9,11,13,15,30,31,32,33,34,35,36,37]),raw in any::<[u8;5]>(),ioa in 0u32..=IOA_MAX) {
            let (width,timed,_)=layout(id).unwrap();
            let mut element=raw[..width].to_vec();
            if timed { element.extend([0,0,0,0,1,1,26]); }
            let mut wire=vec![id,1,3,0,1,0];wire.extend(&ioa.to_le_bytes()[..3]);wire.extend(&element);
            let Asdu::Values{objects,..}=asdu(&wire,0).unwrap()else{unreachable!()};
            prop_assert_eq!(objects[0].ioa,ioa);
            let mut again=wire[..9].to_vec();again.extend(&objects[0].payload[1..]);
            prop_assert_eq!(again,wire);
        }
    }
    #[test]
    fn u_and_calendar() {
        for code in [START_ACT, START_CON, STOP_ACT, STOP_CON, TEST_ACT, TEST_CON] {
            let f = Frame::U(code);
            assert_eq!(Frame::decode(&f.encode().unwrap()[2..]).unwrap(), f);
        }
        assert_eq!(cp56(&[0, 0, 0, 0, 1, 1, 0], 0).unwrap(), Some(946684800000));
        assert!(cp56(&[0, 0, 0, 0, 30, 2, 24], 0).is_err());
        assert_eq!(cp56(&[0, 0, 0x80, 0, 1, 1, 0], 0).unwrap(), None);
    }
    #[test]
    fn sequential_objects_and_float_bits_remain_exact() {
        let mut bytes = vec![13, 0x82, 20, 0, 1, 0, 7, 0, 0];
        bytes.extend([0xff, 0xff, 0xff, 0x7f, 0, 0, 0, 0, 0x80, 0x81]);
        let Asdu::Values { objects, .. } = asdu(&bytes, 0).unwrap() else {
            panic!()
        };
        assert_eq!(
            objects.iter().map(|v| v.ioa).collect::<Vec<_>>(),
            vec![7, 8]
        );
        assert_eq!(objects[0].payload, vec![13, 0xff, 0xff, 0xff, 0x7f, 0]);
        assert_eq!(objects[1].payload, vec![13, 0, 0, 0, 0x80, 0x81]);
        assert_eq!(objects[1].quality, QualityClass::Bad);
    }
}
