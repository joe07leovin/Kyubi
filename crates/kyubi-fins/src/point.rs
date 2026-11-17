use crate::codec;
use kyubi_core::{
    adapter_source::{WireChannel, WireProtocol},
    connection_setup::SetupDraft,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    str::FromStr,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Area {
    Cio,
    Wr,
    Hr,
    Ar,
    Dm,
    Em(Option<u8>),
}
impl FromStr for Area {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        Ok(match s {
            "CIO" => Self::Cio,
            "WR" => Self::Wr,
            "HR" => Self::Hr,
            "AR" => Self::Ar,
            "DM" => Self::Dm,
            "EM" => Self::Em(None),
            _ => {
                let b = s
                    .strip_prefix("EM")
                    .ok_or("Invalid memory area")?
                    .parse::<u8>()
                    .map_err(|_| "Invalid EM bank")?;
                if b > 24 {
                    return Err("Unsupported EM bank".into());
                }
                Self::Em(Some(b))
            }
        })
    }
}
impl fmt::Display for Area {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cio => write!(f, "CIO"),
            Self::Wr => write!(f, "WR"),
            Self::Hr => write!(f, "HR"),
            Self::Ar => write!(f, "AR"),
            Self::Dm => write!(f, "DM"),
            Self::Em(None) => write!(f, "EM"),
            Self::Em(Some(b)) => write!(f, "EM{b}"),
        }
    }
}
impl Area {
    pub fn code(self, bit: bool) -> u8 {
        match (self, bit) {
            (Self::Cio, false) => 0xb0,
            (Self::Cio, true) => 0x30,
            (Self::Wr, false) => 0xb1,
            (Self::Wr, true) => 0x31,
            (Self::Hr, false) => 0xb2,
            (Self::Hr, true) => 0x32,
            (Self::Ar, false) => 0xb3,
            (Self::Ar, true) => 0x33,
            (Self::Dm, false) => 0x82,
            (Self::Dm, true) => 0x02,
            (Self::Em(None), false) => 0x98,
            (Self::Em(None), true) => 0x0a,
            (Self::Em(Some(b)), false) if b < 16 => 0xa0 + b,
            (Self::Em(Some(b)), true) if b < 16 => 0x20 + b,
            (Self::Em(Some(b)), false) => 0x60 + b - 16,
            (Self::Em(Some(b)), true) => 0xe0 + b - 16,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Bit,
    Word,
    Dword,
    Signed,
    Unsigned,
    Real,
}
impl FromStr for Kind {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "bit" => Ok(Self::Bit),
            "word" => Ok(Self::Word),
            "dword" => Ok(Self::Dword),
            "signed" => Ok(Self::Signed),
            "unsigned" => Ok(Self::Unsigned),
            "real" => Ok(Self::Real),
            _ => Err("Invalid point type".into()),
        }
    }
}
impl Kind {
    pub fn units(self) -> u32 {
        match self {
            Self::Dword | Self::Real => 2,
            _ => 1,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Point {
    pub area: Area,
    pub word: u16,
    pub bit: Option<u8>,
    pub kind: Kind,
}
impl fmt::Display for Point {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{}{}",
            self.area,
            if matches!(self.area, Area::Em(Some(_))) {
                ":"
            } else {
                ""
            },
            self.word
        )?;
        if let Some(bit) = self.bit {
            write!(f, ".{bit:02}")?;
        }
        Ok(())
    }
}
impl FromStr for Point {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let (address, bit) = if let Some((a, b)) = s.split_once('.') {
            (a, Some(b.parse::<u8>().map_err(|_| "Invalid bit")?))
        } else {
            (s, None)
        };
        let (area, word) = if let Some((a, w)) = address.split_once(':') {
            let a: Area = a.parse()?;
            if !matches!(a, Area::Em(Some(_))) {
                return Err("Only a banked EM address uses a colon".into());
            }
            (a, w)
        } else {
            let pos = address
                .find(|c: char| c.is_ascii_digit())
                .ok_or("Missing word")?;
            (address[..pos].parse()?, &address[pos..])
        };
        let p = Self {
            area,
            word: word.parse().map_err(|_| "Invalid word")?,
            bit,
            kind: if bit.is_some() { Kind::Bit } else { Kind::Word },
        };
        p.validate()?;
        Ok(p)
    }
}
impl Point {
    pub fn validate(self) -> Result<(), String> {
        if self.bit.is_some() != (self.kind == Kind::Bit)
            || self.bit.is_some_and(|b| b >= codec::BITS_PER_WORD as u8)
            || u32::from(self.word) + self.kind.units() > u32::from(u16::MAX) + 1
        {
            return Err("Point type/bit/range mismatch".into());
        }
        Ok(())
    }
    pub fn from_values(values: &BTreeMap<String, String>) -> Result<Self, String> {
        let get = |k| {
            values
                .get(k)
                .map(String::as_str)
                .ok_or("Missing point field")
        };
        let p = Self {
            area: get("area")?.parse()?,
            word: get("address")?.parse().map_err(|_| "Invalid word")?,
            bit: match get("bit")? {
                "" => None,
                s => Some(s.parse().map_err(|_| "Invalid bit")?),
            },
            kind: get("type")?.parse()?,
        };
        p.validate()?;
        Ok(p)
    }
    pub fn from_channel(channel: &WireChannel) -> Result<Self, String> {
        let declaration = crate::settings::channel_declaration(crate::package::ID)?;
        declaration
            .validate_draft_details(&SetupDraft {
                adapter: declaration.id.clone(),
                values: channel.settings.clone(),
            })
            .map_err(|error| error.to_string())?;
        let p = Self::from_values(&channel.settings)?;
        if channel.protocol.namespace != "fins"
            || channel.encoding != "bytes"
            || channel.address != p.to_string()
        {
            return Err("Point identity does not match its settings".into());
        }
        Ok(p)
    }
    pub fn channel(self) -> WireChannel {
        let kind = match self.kind {
            Kind::Bit => "bit",
            Kind::Word => "word",
            Kind::Dword => "dword",
            Kind::Signed => "signed",
            Kind::Unsigned => "unsigned",
            Kind::Real => "real",
        };
        WireChannel {
            protocol: WireProtocol {
                namespace: "fins".into(),
            },
            address: self.to_string(),
            encoding: "bytes".into(),
            settings: [
                ("area".into(), self.area.to_string()),
                ("address".into(), self.word.to_string()),
                (
                    "bit".into(),
                    self.bit.map(|b| b.to_string()).unwrap_or_default(),
                ),
                ("type".into(), kind.into()),
            ]
            .into(),
        }
    }
    pub fn start(self) -> u32 {
        if let Some(b) = self.bit {
            u32::from(self.word) * codec::BITS_PER_WORD + u32::from(b)
        } else {
            u32::from(self.word)
        }
    }
}
pub(crate) type Unit = (Area, bool, u32);
#[derive(Debug, Clone, Copy)]
pub(crate) struct Block {
    pub area: Area,
    pub bit: bool,
    pub start: u32,
    pub count: u16,
}
impl Block {
    pub fn parameters(self) -> [u8; 6] {
        let word = if self.bit {
            self.start / codec::BITS_PER_WORD
        } else {
            self.start
        };
        let bit = if self.bit {
            (self.start % codec::BITS_PER_WORD) as u8
        } else {
            0
        };
        let w = (word as u16).to_be_bytes();
        let n = self.count.to_be_bytes();
        [self.area.code(self.bit), w[0], w[1], bit, n[0], n[1]]
    }
    pub fn bytes_per_unit(self) -> usize {
        if self.bit { 1 } else { codec::WORD_BYTES }
    }
}
pub(crate) struct Plan {
    pub blocks: Vec<Block>,
    pub needed: BTreeSet<Unit>,
}
pub(crate) fn plan(points: &[Point], max_words: u16) -> Result<Plan, String> {
    if !(1..=codec::MAX_WORDS).contains(&max_words) {
        return Err("Invalid read bound".into());
    }
    let mut grouped = BTreeMap::<(Area, bool), BTreeSet<u32>>::new();
    let mut needed = BTreeSet::new();
    for p in points {
        p.validate()?;
        for unit in p.start()..p.start() + p.kind.units() {
            grouped
                .entry((p.area, p.bit.is_some()))
                .or_default()
                .insert(unit);
            needed.insert((p.area, p.bit.is_some(), unit));
        }
    }
    let mut blocks = Vec::new();
    for ((area, bit), units) in grouped {
        let units = units.into_iter().collect::<Vec<_>>();
        let cap = if bit {
            (u32::from(max_words) * codec::BITS_PER_WORD).min(u32::from(codec::MAX_BITS))
        } else {
            u32::from(max_words)
        };
        let mut index = 0;
        while index < units.len() {
            let start = units[index];
            let end = (start + cap).min(units[units.len() - 1] + 1);
            blocks.push(Block {
                area,
                bit,
                start,
                count: (end - start) as u16,
            });
            while index < units.len() && units[index] < end {
                index += 1;
            }
        }
    }
    Ok(Plan { blocks, needed })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use proptest::prelude::*;
    proptest! {#[test]fn address_roundtrip(word in any::<u16>(),bit in 0u8..16,bank in 0u8..=24){
        for area in [Area::Cio,Area::Wr,Area::Hr,Area::Ar,Area::Dm,Area::Em(None),Area::Em(Some(bank))]{
            for b in [None,Some(bit)]{let p=Point{area,word,bit:b,kind:if b.is_some(){Kind::Bit}else{Kind::Word}};prop_assert_eq!(p.to_string().parse::<Point>().unwrap(),p);}
        }
    }}
    #[test]
    fn coalescing_minimises_reads_without_crossing_area_or_bound() {
        let mut ps = vec![
            "DM0".parse::<Point>().unwrap(),
            "DM3".parse().unwrap(),
            "WR0".parse().unwrap(),
            "EM1:0".parse().unwrap(),
            "CIO0.05".parse().unwrap(),
        ];
        ps[1].kind = Kind::Dword;
        let p = plan(&ps, 4).unwrap();
        let dm = p
            .blocks
            .iter()
            .filter(|b| b.area == Area::Dm)
            .collect::<Vec<_>>();
        assert_eq!(dm.len(), 2);
        assert_eq!((dm[0].start, dm[0].count), (0, 4));
        assert_eq!((dm[1].start, dm[1].count), (4, 1));
        assert!(p.blocks.iter().all(|b| if b.bit {
            u32::from(b.count) <= 4 * codec::BITS_PER_WORD
        } else {
            b.count <= 4
        }));
        assert!(p.needed.contains(&(Area::Dm, false, 4)));
        assert_eq!(Area::Em(Some(16)).code(false), 0x60);
    }
    #[test]
    fn malformed_addresses_and_type_extent_fail() {
        for s in ["DM65536", "CIO0.16", "EM25:0", "WR1:0", "DM1.x"] {
            assert!(s.parse::<Point>().is_err(), "{s}");
        }
        let mut p = "DM65535".parse::<Point>().unwrap();
        p.kind = Kind::Real;
        assert!(p.validate().is_err());
    }
}
