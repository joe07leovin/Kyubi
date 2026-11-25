//! Modbus register maps as data. A map names each point of a device: its address
//! (`table/register/type[/order]`, the native-modbus-read point without its unit), name,
//! engineering unit, scale and offset, value meanings (`0 = stopped`), and the physical
//! quantity it claims to be (for the physics checks). A device-profile pack is a map with who
//! made the device and how to recognise it (Modbus device identification, or model registers).
//! Packs are strict TOML (kyubi-strict); nothing here reads a device or a file.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub mod physics;
pub mod shape;

/// Why a map or pack is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Refused(pub String);

fn refused(why: impl Into<String>) -> Refused {
    Refused(why.into())
}

/// Who made the device and where the map comes from.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct About {
    /// The pack's name.
    pub name: String,
    /// The maker.
    pub maker: String,
    /// The model or family.
    pub model: String,
    /// Where the map was taken from (a public manual, a person's confirmation).
    pub source: String,
    /// Its licence.
    pub licence: String,
    /// How a device is recognised as this one.
    #[serde(default)]
    pub identity: Option<Identity>,
}

/// How a device says what it is.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Identity {
    /// Modbus device identification (function 43/14) object 0, VendorName.
    #[serde(default)]
    pub vendor: Option<String>,
    /// Object 1, ProductCode.
    #[serde(default)]
    pub product_code: Option<String>,
    /// A register holding a model number, and the number it holds for this device.
    #[serde(default)]
    pub model_register: Option<ModelRegister>,
}

/// A model number in a register (devices without device identification).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModelRegister {
    /// Its address (`holding/28/uint16`).
    pub address: String,
    /// The number this device holds there.
    pub value: f64,
}

/// One point of a map.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MapPoint {
    /// Its name.
    pub name: String,
    /// `table/register/type[/order]`.
    pub address: String,
    /// Engineering unit.
    #[serde(default)]
    pub unit: Option<String>,
    /// Engineering value = raw * scale + offset.
    #[serde(default = "one")]
    pub scale: f64,
    /// See `scale`.
    #[serde(default)]
    pub offset: f64,
    /// What raw values mean (`"0" = "stopped"`).
    #[serde(default)]
    pub meanings: BTreeMap<String, String>,
    /// The physical quantity it claims to be (`voltage`, `current`, `power`, `energy`,
    /// `frequency`, `power_factor`, `run_state`), and its phase when it has one.
    #[serde(default)]
    pub quantity: Option<String>,
    /// `L1`, `L2`, `L3`, or none.
    #[serde(default)]
    pub phase: Option<String>,
}

fn one() -> f64 {
    1.0
}

impl MapPoint {
    /// The engineering value of a raw value.
    pub fn engineering(&self, raw: f64) -> f64 {
        raw * self.scale + self.offset
    }
    /// What a raw value means, when the map says.
    pub fn meaning(&self, raw: f64) -> Option<&str> {
        if raw.fract() != 0.0 {
            return None;
        }
        self.meanings.get(&format!("{raw:.0}")).map(String::as_str)
    }
}

/// A device-profile pack: who and what, and its points.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    /// Who made it and where the map comes from.
    pub pack: About,
    /// Its points.
    #[serde(default)]
    pub point: Vec<MapPoint>,
}

const TABLES: [&str; 4] = ["coil", "discrete", "holding", "input"];
const ORDERS: [&str; 4] = ["ABCD", "CDAB", "BADC", "DCBA"];

/// Whether a map address is one native-modbus-read reads (`table/register/type[/order]`).
pub fn valid_address(address: &str) -> bool {
    let parts: Vec<&str> = address.split('/').collect();
    if !(3..=4).contains(&parts.len()) || !TABLES.contains(&parts[0]) {
        return false;
    }
    let Ok(register) = parts[1].parse::<u16>() else {
        return false;
    };
    let bits = matches!(parts[0], "coil" | "discrete");
    let width: u32 = match parts[2] {
        "bool" if bits => 1,
        _ if bits => return false,
        "int16" | "uint16" => 1,
        "int32" | "uint32" | "float32" => 2,
        "int64" | "uint64" | "float64" => 4,
        w if w.starts_with("bit") => match w[3..].parse::<u8>() {
            Ok(n) if n < 16 => 1,
            _ => return false,
        },
        w if w.starts_with("string") => match w[6..].parse::<u32>() {
            Ok(n) if (1..=125).contains(&n) => n,
            _ => return false,
        },
        _ => return false,
    };
    let order_ok = parts
        .get(3)
        .is_none_or(|o| ORDERS.contains(o) && !bits && !parts[2].starts_with("bit"));
    order_ok && u32::from(register) + width <= 65_536
}

impl Pack {
    /// A pack from strict TOML, checked: every address readable, names distinct, scales
    /// finite and not zero.
    ///
    /// # Errors
    /// Not a valid pack, with the reason.
    pub fn parse(text: &str) -> Result<Self, Refused> {
        let pack: Self = kyubi_strict::load(
            text,
            kyubi_strict::Format::Toml,
            kyubi_strict::Limits::shipped(),
        )
        .map_err(|e| refused(e.to_string()))?;
        pack.check()?;
        Ok(pack)
    }

    /// Check a pack built in code (a confirmed import).
    ///
    /// # Errors
    /// A point is not valid, with the reason.
    pub fn check(&self) -> Result<(), Refused> {
        let mut names = std::collections::BTreeSet::new();
        for p in &self.point {
            if !valid_address(&p.address) {
                return Err(refused(format!(
                    "{}: {} is not a register address",
                    p.name, p.address
                )));
            }
            if p.name.trim().is_empty() || !names.insert(p.name.as_str()) {
                return Err(refused(format!(
                    "{}: a point needs its own name",
                    p.address
                )));
            }
            if !p.scale.is_finite() || p.scale == 0.0 || !p.offset.is_finite() {
                return Err(refused(format!(
                    "{}: scale and offset are finite numbers, scale not 0",
                    p.name
                )));
            }
        }
        if let Some(m) = self
            .pack
            .identity
            .as_ref()
            .and_then(|i| i.model_register.as_ref())
            && !valid_address(&m.address)
        {
            return Err(refused(format!(
                "identity: {} is not a register address",
                m.address
            )));
        }
        Ok(())
    }

    /// The native-modbus-read points of this map for a device at `unit`.
    pub fn points(&self, unit: u8) -> Vec<String> {
        self.point
            .iter()
            .map(|p| format!("{unit}/{}", p.address))
            .collect()
    }

    /// The point at a native-modbus-read address (any unit).
    pub fn point_at(&self, address: &str) -> Option<&MapPoint> {
        let local = address.split_once('/').map_or(address, |(_, rest)| rest);
        self.point.iter().find(|p| p.address == local)
    }

    /// The pack as strict TOML (a confirmed map exported to share: the map only, never values).
    ///
    /// # Errors
    /// The pack does not serialise.
    pub fn to_toml(&self) -> Result<String, Refused> {
        toml_text(self)
    }
}

fn toml_text(pack: &Pack) -> Result<String, Refused> {
    // A small writer keeps the dependency set to the strict loader: TOML from a JSON-like walk.
    let mut out = String::from("[pack]\n");
    let a = &pack.pack;
    for (k, v) in [
        ("name", &a.name),
        ("maker", &a.maker),
        ("model", &a.model),
        ("source", &a.source),
        ("licence", &a.licence),
    ] {
        out.push_str(&format!("{k} = {}\n", quote(v)));
    }
    if let Some(id) = &a.identity {
        out.push_str("\n[pack.identity]\n");
        if let Some(v) = &id.vendor {
            out.push_str(&format!("vendor = {}\n", quote(v)));
        }
        if let Some(v) = &id.product_code {
            out.push_str(&format!("product_code = {}\n", quote(v)));
        }
        if let Some(m) = &id.model_register {
            out.push_str(&format!(
                "model_register = {{ address = {}, value = {} }}\n",
                quote(&m.address),
                number(m.value)?
            ));
        }
    }
    for p in &pack.point {
        out.push_str("\n[[point]]\n");
        out.push_str(&format!(
            "name = {}\naddress = {}\n",
            quote(&p.name),
            quote(&p.address)
        ));
        if let Some(u) = &p.unit {
            out.push_str(&format!("unit = {}\n", quote(u)));
        }
        out.push_str(&format!(
            "scale = {}\noffset = {}\n",
            number(p.scale)?,
            number(p.offset)?
        ));
        if let Some(q) = &p.quantity {
            out.push_str(&format!("quantity = {}\n", quote(q)));
        }
        if let Some(ph) = &p.phase {
            out.push_str(&format!("phase = {}\n", quote(ph)));
        }
        if !p.meanings.is_empty() {
            let items: Vec<String> = p
                .meanings
                .iter()
                .map(|(k, v)| format!("{} = {}", quote(k), quote(v)))
                .collect();
            out.push_str(&format!("meanings = {{ {} }}\n", items.join(", ")));
        }
    }
    Ok(out)
}

fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn number(v: f64) -> Result<String, Refused> {
    if !v.is_finite() {
        return Err(refused("a number is not finite"));
    }
    Ok(if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{v:.1}")
    } else {
        format!("{v}")
    })
}

/// What a device said about itself (device identification, model registers read).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Said {
    /// VendorName.
    pub vendor: Option<String>,
    /// ProductCode.
    pub product_code: Option<String>,
    /// Register values read at the packs' model registers (address, value).
    pub registers: Vec<(String, f64)>,
}

/// The pack a device's identity selects: vendor and product code both matching (case and
/// surrounding space ignored), else a model register holding the pack's number. `None` when no
/// pack matches, or when two do (a person chooses).
pub fn choose<'p>(packs: &'p [Pack], said: &Said) -> Option<&'p Pack> {
    let same = |a: &Option<String>, b: &Option<String>| match (a, b) {
        (Some(a), Some(b)) => a.trim().eq_ignore_ascii_case(b.trim()),
        _ => false,
    };
    let by_identity: Vec<&Pack> = packs
        .iter()
        .filter(|p| {
            p.pack.identity.as_ref().is_some_and(|i| {
                same(&i.vendor, &said.vendor) && same(&i.product_code, &said.product_code)
            })
        })
        .collect();
    let found = if by_identity.is_empty() {
        packs
            .iter()
            .filter(|p| {
                p.pack
                    .identity
                    .as_ref()
                    .and_then(|i| i.model_register.as_ref())
                    .is_some_and(|m| {
                        said.registers
                            .iter()
                            .any(|(a, v)| a == &m.address && *v == m.value)
                    })
            })
            .collect()
    } else {
        by_identity
    };
    match found.as_slice() {
        [one] => Some(one),
        _ => None,
    }
}

/// The shipped EXAMPLE packs (context/register-maps).
pub fn shipped() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            "example-energy-meter.toml",
            include_str!("../../../context/register-maps/example-energy-meter.toml"),
        ),
        (
            "example-vfd.toml",
            include_str!("../../../context/register-maps/example-vfd.toml"),
        ),
    ]
}

#[cfg(test)]
mod tests;
