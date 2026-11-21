use crate::{
    codec,
    profile::{AreaRow, TypeRow, profile},
};
use kyubi_adapter_contract::{
    adapter_source::{WireChannel, WireProtocol},
    connection_setup::SetupDraft,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    str::FromStr,
};

/// One reviewed memory area (`memory.toml`), ordered as listed.
#[derive(Clone, Copy)]
pub(crate) struct Area {
    index: usize,
    row: &'static AreaRow,
}
impl PartialEq for Area {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index
    }
}
impl Eq for Area {}
impl PartialOrd for Area {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Area {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.index.cmp(&other.index)
    }
}
impl fmt::Debug for Area {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.row.name)
    }
}
impl FromStr for Area {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let p = profile()?;
        let index = p.area(s)?;
        Ok(Self {
            index,
            row: &p.areas[index],
        })
    }
}
impl fmt::Display for Area {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.row.name)
    }
}
impl Area {
    pub fn code(self, bit: bool) -> u8 {
        if bit { self.row.bit } else { self.row.word }
    }
    fn banked(self) -> bool {
        self.row.family.is_some()
    }
}
/// One reviewed point type (`layouts.toml`).
#[derive(Clone, Copy)]
pub(crate) struct Kind {
    index: usize,
    row: &'static TypeRow,
}
impl PartialEq for Kind {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index
    }
}
impl Eq for Kind {}
impl fmt::Debug for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.row.name)
    }
}
impl FromStr for Kind {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        Self::at(profile()?.kind(s)?)
    }
}
impl Kind {
    fn at(index: usize) -> Result<Self, String> {
        let row = profile()?.types.get(index).ok_or("Invalid point type")?;
        Ok(Self { index, row })
    }
    /// The type of an address with a bit number.
    pub fn bit() -> Result<Self, String> {
        Self::at(profile()?.bit)
    }
    /// The type of a word address without a declared type.
    pub fn word() -> Result<Self, String> {
        Self::at(profile()?.word)
    }
    pub fn units(self) -> u32 {
        self.row.units
    }
    fn is_bit(self) -> bool {
        self.row.bit
    }
    /// The shared layout this type's value is sealed through.
    pub fn layout(self) -> &'static kyubi_clr::layout::FieldLanguage {
        &self.row.layout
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
            if self.area.banked() { ":" } else { "" },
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
            if !a.banked() {
                return Err(profile()?.colon());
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
            kind: if bit.is_some() {
                Kind::bit()?
            } else {
                Kind::word()?
            },
        };
        p.validate()?;
        Ok(p)
    }
}
impl Point {
    pub fn validate(self) -> Result<(), String> {
        if self.bit.is_some() != self.kind.is_bit()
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
            || channel.encoding != p.kind.layout().encoding().name()
            || channel.address != p.to_string()
        {
            return Err("Point identity does not match its settings".into());
        }
        Ok(p)
    }
    pub fn channel(self) -> WireChannel {
        WireChannel {
            protocol: WireProtocol {
                namespace: "fins".into(),
            },
            address: self.to_string(),
            encoding: self.kind.layout().encoding().name().into(),
            settings: [
                ("area".into(), self.area.to_string()),
                ("address".into(), self.word.to_string()),
                (
                    "bit".into(),
                    self.bit.map(|b| b.to_string()).unwrap_or_default(),
                ),
                ("type".into(), self.kind.row.name.clone()),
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
        crate::profile::unit_bytes(self.bit)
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
        for area in ["CIO","WR","HR","AR","DM","EM",&format!("EM{bank}")]{let area:Area=area.parse().unwrap();
            for b in [None,Some(bit)]{let p=Point{area,word,bit:b,kind:if b.is_some(){Kind::bit().unwrap()}else{Kind::word().unwrap()}};prop_assert_eq!(p.to_string().parse::<Point>().unwrap(),p);}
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
        ps[1].kind = "dword".parse().unwrap();
        let p = plan(&ps, 4).unwrap();
        let dm = p
            .blocks
            .iter()
            .filter(|b| b.area == "DM".parse().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(dm.len(), 2);
        assert_eq!((dm[0].start, dm[0].count), (0, 4));
        assert_eq!((dm[1].start, dm[1].count), (4, 1));
        assert!(p.blocks.iter().all(|b| if b.bit {
            u32::from(b.count) <= 4 * codec::BITS_PER_WORD
        } else {
            b.count <= 4
        }));
        assert!(p.needed.contains(&("DM".parse().unwrap(), false, 4)));
        assert_eq!("EM16".parse::<Area>().unwrap().code(false), 0x60);
    }
    #[test]
    fn malformed_addresses_and_type_extent_fail() {
        for s in ["DM65536", "CIO0.16", "EM25:0", "WR1:0", "DM1.x"] {
            assert!(s.parse::<Point>().is_err(), "{s}");
        }
        let mut p = "DM65535".parse::<Point>().unwrap();
        p.kind = "real".parse().unwrap();
        assert!(p.validate().is_err());
    }
}
