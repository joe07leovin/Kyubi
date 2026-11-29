//! The drawing engine (docs/designs/drawing-engine.md). A caller says what to draw: things, each
//! perhaps placed by its source on a sheet of its own, and the ties between them. The engine
//! decides where each thing sits and how each tie runs; a renderer (a SCADA pack, Kyubi's own
//! preview, an export) only draws what was decided, so every picture of one group is the same.
//! It knows no SCADA, browser, document kind or standard, and opens no file.
//!
//! This first slice holds the arrangement the generator had: a group a source placed keeps the
//! source's positions, scaled to the span; a group no source placed is one row in the order
//! given. Further arrangements come as strategies beside these.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

mod layered;

/// How a group no source placed is arranged. A group a source placed always keeps the
/// source's positions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Arrangement {
    /// One row in the order given (what the SCADA packs drew first).
    #[default]
    Row,
    /// Columns along the ties, with square-cornered ties that cross no thing.
    Layered,
}

/// Arrange one group the way a setting asks.
pub fn arrange_as<'a>(
    arrangement: Arrangement,
    things: &[Thing<'a>],
    ties: &[Tie<'_>],
    settings: Settings,
) -> Result<Arranged<'a>, Error> {
    if arrangement == Arrangement::Row || things.iter().any(|thing| thing.placed.is_some()) {
        return arrange(things, ties, settings);
    }
    layered::arrange(things, ties, settings)
}

/// Why a group cannot be drawn.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The group's things were placed on sheets of different sources: they cannot be overlaid.
    #[error("positions from different drawing frames")]
    Frames,
    /// Anything else, with its reason.
    #[error("{0}")]
    Refused(String),
}

fn refused(why: &str) -> Error {
    Error::Refused(why.to_owned())
}

/// Sizes and spacing, in the renderer's own units (pixels for SVG). Data, never the engine's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// From one column to the next.
    pub column: i64,
    /// From one row to the next.
    pub row: i64,
    /// A thing's width.
    pub node_width: i64,
    /// A thing's height.
    pub node_height: i64,
    /// Space around the drawing.
    pub margin: i64,
    /// Room kept under a thing for its name; a routed tie never runs there.
    #[serde(default)]
    pub label: i64,
    /// How wide a name may be, centred under its thing. Where it is wider than the thing, a
    /// routed tie keeps clear of it.
    #[serde(default)]
    pub label_width: i64,
    /// How many times a layered arrangement reorders each column by where its neighbours sit
    /// (down, up, down, ...): more crosses fewer ties and costs more time. 0 keeps the order given.
    #[serde(default)]
    pub sweeps: usize,
    /// The longer side of a source's sheet, in these units; needed only where a source placed
    /// something.
    pub span: Option<i64>,
}

/// Where a source placed a thing on its own sheet.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Placed {
    /// The sheet: the source's version and its frame. Things on different sheets are not drawn
    /// together.
    pub frame: (String, String),
    /// The thing's offset from the sheet's corner, in the sheet's units.
    pub offset: [i128; 2],
    /// The sheet's width and height, in the same units.
    pub size: [i128; 2],
}

/// One thing to draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thing<'a> {
    /// Its identity in the caller's model.
    pub id: &'a str,
    /// Where its source placed it, if one did.
    pub placed: Option<&'a Placed>,
}

/// One tie between two things.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tie<'a> {
    /// Where it starts.
    pub from: &'a str,
    /// Where it ends.
    pub to: &'a str,
}

/// Where one thing sits: its top left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Node<'a> {
    /// The thing.
    pub id: &'a str,
    /// Left.
    pub x: i64,
    /// Top.
    pub y: i64,
}

/// How one tie runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Path {
    /// Which tie, by its place in the ties given.
    pub tie: usize,
    /// Start, across.
    pub x1: i64,
    /// End, across.
    pub x2: i64,
    /// Start, down.
    pub y1: i64,
    /// End, down.
    pub y2: i64,
    /// In a row no source placed: the tie runs back or skips a column, so it goes around.
    pub detour: bool,
    /// On a source's sheet: the tie turns a corner.
    pub elbow: bool,
    /// Where the tie runs, corner by corner, from start to end, when the arrangement routes
    /// it; empty when a renderer draws it between `x1, y1` and `x2, y2` itself.
    pub points: Vec<[i64; 2]>,
}

/// What was decided for one group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Arranged<'a> {
    /// Every thing: those the sheet places, in the order given, then the unplaced ones in a row
    /// below the sheet.
    pub nodes: Vec<Node<'a>>,
    /// Every tie whose two ends are placed, in the order given.
    pub paths: Vec<Path>,
    /// The sheet the group follows, when a source placed any of its things.
    pub frame: Option<&'a (String, String)>,
    /// Things the group's sheet does not place: never guessed into the source's picture, but
    /// still drawn, in a row below the sheet, so a screen shows every machine.
    pub unplaced: Vec<&'a str>,
}

/// Arrange one group. The same things and ties always give the same answer, and moving one
/// placed thing moves only that thing and its ties.
pub fn arrange<'a>(
    things: &[Thing<'a>],
    ties: &[Tie<'_>],
    settings: Settings,
) -> Result<Arranged<'a>, Error> {
    let mut frames: Vec<&'a (String, String)> = things
        .iter()
        .filter_map(|thing| thing.placed.map(|p| &p.frame))
        .collect();
    frames.sort();
    frames.dedup();
    if frames.len() > 1 {
        return Err(Error::Frames);
    }
    let frame = frames.first().copied();
    let mut unplaced = Vec::new();
    let mut positions = BTreeMap::new();
    let mut nodes = Vec::new();
    for thing in things {
        let (x, y) = if let Some(point) = thing.placed {
            given(point, settings)?
        } else if frame.is_some() {
            unplaced.push(thing.id);
            continue;
        } else {
            row(nodes.len(), settings)?
        };
        positions.insert(thing.id, (x, y));
        nodes.push(Node { id: thing.id, x, y });
    }
    // Below the sheet (it spans `margin..margin + span`), one row: where an unplaced thing sits
    // depends on no placed thing, so moving one placed thing still moves only that thing.
    if frame.is_some() && !unplaced.is_empty() {
        let span = settings
            .span
            .filter(|n| *n > 0)
            .ok_or_else(|| refused("a filed drawing needs a positive drawing_span"))?;
        let below = settings
            .margin
            .checked_add(span)
            .and_then(|n| n.checked_add(settings.row))
            .ok_or_else(|| refused("area height overflows grid"))?;
        for (column, id) in unplaced.iter().enumerate() {
            let (x, _) = row(column, settings)?;
            positions.insert(id, (x, below));
            nodes.push(Node { id, x, y: below });
        }
    }
    let mut paths = Vec::new();
    for (index, tie) in ties.iter().enumerate() {
        let (Some(&(x1, y1)), Some(&(x2, y2))) = (positions.get(tie.from), positions.get(tie.to))
        else {
            continue;
        };
        let centre = |at: i64, half: i64| {
            at.checked_add(half)
                .ok_or_else(|| refused("area coordinate overflow"))
        };
        let start = centre(x1, settings.node_width / 2)?;
        let end = centre(x2, settings.node_width / 2)?;
        let start_y = centre(y1, settings.node_height / 2)?;
        let end_y = centre(y2, settings.node_height / 2)?;
        paths.push(Path {
            tie: index,
            x1: start,
            x2: end,
            y1: start_y,
            y2: end_y,
            detour: frame.is_none()
                && (end <= start || end.abs_diff(start) > settings.column.unsigned_abs()),
            elbow: frame.is_some() && start != end && start_y != end_y,
            points: Vec::new(),
        });
    }
    Ok(Arranged {
        nodes,
        paths,
        frame,
        unplaced,
    })
}

/// A thing the source placed: its offset on the sheet, scaled so the sheet's longer side is
/// the span, inside the margin.
fn given(point: &Placed, settings: Settings) -> Result<(i64, i64), Error> {
    let span = settings
        .span
        .filter(|n| *n > 0)
        .ok_or_else(|| refused("a filed drawing needs a positive drawing_span"))?;
    let longest = point.size[0].max(point.size[1]);
    if point.size.iter().any(|n| *n <= 0) {
        return Err(refused("invalid drawing frame"));
    }
    let axis = |offset: i128| -> Result<i64, Error> {
        let scaled = offset
            .checked_mul(i128::from(span))
            .ok_or_else(|| refused("drawing scale overflow"))?
            / longest;
        i64::try_from(scaled)
            .ok()
            .and_then(|n| n.checked_add(settings.margin))
            .ok_or_else(|| refused("drawing coordinate overflow"))
    };
    Ok((axis(point.offset[0])?, axis(point.offset[1])?))
}

/// A group no source placed: one row, each thing in the next column.
fn row(placed: usize, settings: Settings) -> Result<(i64, i64), Error> {
    let column = i64::try_from(placed).map_err(|_| refused("too many columns"))?;
    let x = column
        .checked_mul(settings.column)
        .and_then(|n| n.checked_add(settings.margin))
        .ok_or_else(|| refused("area width overflows grid"))?;
    Ok((x, settings.row))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
