//! The Sparkplug session's half of the CLR's metric form (hole 60): the metric list the CLR
//! writer built for one record, as the codec's metric. Only datatype names become the codec's
//! datatypes here (its one table, [`DataType::from_name`]); every value, time and property is the
//! writer's. Framing, births, aliases and `seq` stay with the session (kokonoe_sparkplug).
use kyubi_clr::output::{Cell, MetricList};
use kyubi_sparkplug::{DataType, Metric, MetricValue, Property, PropertyValue};

/// What the formats a Sparkplug output loads its profile through carry: the codec's datatypes
/// (each with the value kind it carries, the kinds a property carries, and each one's code, which
/// a template definition's version covers) and the Sparkplug language whose quality table the
/// quality property is written from.
///
/// # Errors
/// The shipped output-format settings or the language do not read.
pub fn formats() -> Result<kyubi_clr::output::Formats, String> {
    Ok(with_codec(
        kyubi_clr::writer::shipped_formats()
            .map_err(|e| e.to_string())?
            .with_language(
                "sparkplug-b",
                &kyubi_sink_process::data::text(
                    "sparkplug-b.json",
                    include_str!("../../../context/languages/sparkplug-b.json"),
                )?,
            ),
    ))
}

/// `formats` carrying the codec's datatypes (each with the value kind it carries, the kinds a
/// property carries, and each datatype's code): the codec's one table, injected wherever this output loads a profile.
#[must_use]
pub fn with_codec(formats: kyubi_clr::output::Formats) -> kyubi_clr::output::Formats {
    formats
        .with_metric_datatypes(DataType::value_kinds(), DataType::property_kinds())
        .with_metric_codes(DataType::codes())
}

/// The one metric of `list` as the codec writes it: nameless and without alias (the session
/// names it in a birth and aliases it in data). `announced` is the datatype its birth announced:
/// a metric whose record carries no value goes out null under it, never under a guessed type.
///
/// # Errors
/// The list holds other than one metric (this output publishes one metric per point), names a
/// datatype the codec does not write, or holds a value or property its datatype cannot carry.
pub fn metric(list: &MetricList, announced: DataType) -> Result<Metric, String> {
    let [metric] = list.metrics() else {
        return Err(format!(
            "the format writes {} metrics for this record; a Sparkplug point is one metric",
            list.metrics().len()
        ));
    };
    let written = match metric.datatype() {
        Some(name) => datatype(name)?,
        None => announced,
    };
    converted(metric, written)
}

/// One CLR metric as the codec writes it, under `written`: nameless and without alias.
///
/// # Errors
/// Its value or a property does not fit its datatype, or a property names a datatype the codec
/// does not write.
pub(crate) fn converted(
    metric: &kyubi_clr::output::Metric,
    written: DataType,
) -> Result<Metric, String> {
    Ok(Metric {
        name: None,
        alias: None,
        timestamp: metric.timestamp_ms().and_then(|t| u64::try_from(t).ok()),
        datatype: written,
        is_historical: false,
        value: value(metric.value(), written)?,
        properties: properties(metric.properties())?,
    })
}

/// The CLR's properties as the codec's, in order.
///
/// # Errors
/// A property names a datatype the codec does not write, or its value does not fit it.
pub(crate) fn properties(
    properties: &[kyubi_clr::output::Property],
) -> Result<Vec<Property>, String> {
    properties
        .iter()
        .map(|p| {
            Ok(Property {
                key: p.name().to_owned(),
                value: property(p.value(), datatype(p.datatype())?)?,
            })
        })
        .collect()
}

/// The codec's datatype of a CLR datatype name.
///
/// # Errors
/// The codec does not write it.
pub(crate) fn datatype(name: &str) -> Result<DataType, String> {
    DataType::from_name(name)
        .ok_or_else(|| format!("datatype `{name}` is not one this Sparkplug codec writes"))
}

fn refused(cell: &Cell, datatype: DataType) -> String {
    format!("a {cell:?} value is not a Sparkplug {datatype:?}")
}

/// The metric value of `cell` written as `datatype`; `None` is published `is_null`.
fn value(cell: &Cell, datatype: DataType) -> Result<Option<MetricValue>, String> {
    use MetricValue as V;
    let integer = |v: i64| MetricValue::integer(datatype, v).ok_or_else(|| refused(cell, datatype));
    Ok(Some(match (cell, datatype) {
        (Cell::Null(_), _) => return Ok(None),
        (Cell::Bool(b), DataType::Boolean) => V::Boolean(*b),
        (Cell::I8(v), _) => integer(i64::from(*v))?,
        (Cell::I16(v), _) => integer(i64::from(*v))?,
        (Cell::I32(v), _) => integer(i64::from(*v))?,
        (Cell::I64(v), _) => integer(*v)?,
        (Cell::U8(v), _) => integer(i64::from(*v))?,
        (Cell::U16(v), _) => integer(i64::from(*v))?,
        (Cell::U32(v), _) => integer(i64::from(*v))?,
        (Cell::U64(v), DataType::UInt64) => V::Long(*v),
        (Cell::TimeMs(v), DataType::DateTime) => integer(*v)?,
        (Cell::F32(v), DataType::Float) => V::Float(*v),
        (Cell::F64(v), DataType::Double) => V::Double(*v),
        (Cell::Text(t), DataType::String) => V::String(t.clone()),
        (Cell::Bytes(b), DataType::Bytes) => V::Bytes(b.clone()),
        _ => return Err(refused(cell, datatype)),
    }))
}

/// The property value of `cell` written as `datatype` (null when the cell is).
fn property(cell: &Cell, datatype: DataType) -> Result<PropertyValue, String> {
    use DataType as D;
    use PropertyValue as P;
    let null = matches!(cell, Cell::Null(_));
    let int = |cell: &Cell| -> Option<i64> {
        Some(match cell {
            Cell::I8(v) => i64::from(*v),
            Cell::I16(v) => i64::from(*v),
            Cell::I32(v) => i64::from(*v),
            Cell::I64(v) => *v,
            Cell::U8(v) => i64::from(*v),
            Cell::U16(v) => i64::from(*v),
            Cell::U32(v) => i64::from(*v),
            Cell::U64(v) => i64::try_from(*v).ok()?,
            Cell::TimeMs(v) => *v,
            _ => return None,
        })
    };
    let fits = |ok: bool| {
        if ok || null {
            Ok(())
        } else {
            Err(refused(cell, datatype))
        }
    };
    let whole = int(cell);
    Ok(match datatype {
        D::UInt8 => {
            let v = whole.and_then(|v| u8::try_from(v).ok());
            fits(v.is_some())?;
            P::UInt8(v)
        }
        D::Int32 => {
            let v = whole.and_then(|v| i32::try_from(v).ok());
            fits(v.is_some())?;
            P::Int32(v)
        }
        D::Int64 => {
            fits(whole.is_some())?;
            P::Int64(whole)
        }
        D::UInt32 => {
            let v = whole.and_then(|v| u32::try_from(v).ok());
            fits(v.is_some())?;
            P::UInt32(v)
        }
        D::UInt64 => {
            let v = match cell {
                Cell::U64(v) => Some(*v),
                _ => whole.and_then(|v| u64::try_from(v).ok()),
            };
            fits(v.is_some())?;
            P::UInt64(v)
        }
        D::DateTime => {
            let v = whole.and_then(|v| u64::try_from(v).ok());
            fits(v.is_some())?;
            P::DateTime(v)
        }
        D::String => match cell {
            Cell::Text(t) => P::String(Some(t.clone())),
            _ => {
                fits(false)?;
                P::String(None)
            }
        },
        D::Float => match cell {
            Cell::F32(v) => P::Float(Some(*v)),
            _ => {
                fits(false)?;
                P::Float(None)
            }
        },
        D::Double => match cell {
            Cell::F64(v) => P::Double(Some(*v)),
            _ => {
                fits(false)?;
                P::Double(None)
            }
        },
        D::Boolean => match cell {
            Cell::Bool(v) => P::Boolean(Some(*v)),
            _ => {
                fits(false)?;
                P::Boolean(None)
            }
        },
        // The specification has no bytes or template property (a profile refuses one at load).
        D::Int8 | D::Int16 | D::UInt16 | D::Bytes | D::Template => {
            return Err(refused(cell, datatype));
        }
    })
}
