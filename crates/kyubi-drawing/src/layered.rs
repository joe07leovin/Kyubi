//! The `layered` arrangement, for a group no source placed: things in columns along the ties,
//! read left to right, and every tie run with square corners through the gaps between columns
//! and between rows, so no tie crosses a thing.
//!
//! Columns: a thing nothing leads to is in the first column; every other is one past the
//! furthest thing that leads to it, with the passes bounded by the number of things so a loop
//! ends where the bound leaves it. Rows: in each column, things are ordered by where the things
//! they are tied to sit (down the columns, then back up, then down again), ties broken by the
//! order given, so the same input always gives the same picture.
//!
//! A tie leaves a thing at the middle of its right side and enters at the middle of the left
//! side. Between neighbouring columns it turns once in the gap; further, or backwards, it runs
//! along the gap between two rows, which no thing occupies. Ties sharing a gap are spread across
//! it so they do not lie on top of each other.
use crate::{Arranged, Error, Node, Path, Settings, Thing, Tie, refused};
use std::collections::BTreeMap;

/// How many times the rows are reordered: down, up, down.
const SWEEPS: usize = 3;

pub(crate) fn arrange<'a>(
    things: &[Thing<'a>],
    ties: &[Tie<'_>],
    settings: Settings,
) -> Result<Arranged<'a>, Error> {
    let col_gap = settings.column - settings.node_width;
    let row_gap = settings.row - settings.node_height;
    if settings.node_width <= 0 || settings.node_height <= 0 || col_gap <= 1 || row_gap <= 1 {
        return Err(refused(
            "a layered drawing needs things of some size and room between columns and rows",
        ));
    }
    let index: BTreeMap<&str, usize> = things.iter().enumerate().map(|(i, t)| (t.id, i)).collect();
    let edges: Vec<(usize, usize, usize)> = ties
        .iter()
        .enumerate()
        .filter_map(|(n, tie)| {
            let (from, to) = (*index.get(tie.from)?, *index.get(tie.to)?);
            (from != to).then_some((n, from, to))
        })
        .collect();
    // A tie that closes a loop is drawn, but does not decide columns: walking the ties from
    // the things nothing leads to (then the rest, in the order given), a tie back to a thing
    // still being walked closes a loop.
    let mut out_ties: Vec<Vec<(usize, usize)>> = vec![Vec::new(); things.len()];
    let mut leads_in = vec![false; things.len()];
    for &(n, from, to) in &edges {
        out_ties[from].push((n, to));
        leads_in[to] = true;
    }
    let mut closing = std::collections::BTreeSet::new();
    let mut state = vec![0_u8; things.len()];
    let starts = (0..things.len())
        .filter(|&i| !leads_in[i])
        .chain((0..things.len()).filter(|&i| leads_in[i]));
    for start in starts {
        if state[start] != 0 {
            continue;
        }
        state[start] = 1;
        let mut stack = vec![(start, 0_usize)];
        while let Some((at, next)) = stack.last_mut() {
            let at = *at;
            if let Some(&(n, to)) = out_ties[at].get(*next) {
                *next += 1;
                match state[to] {
                    0 => {
                        state[to] = 1;
                        stack.push((to, 0));
                    }
                    1 => {
                        closing.insert(n);
                    }
                    _ => {}
                }
            } else {
                state[at] = 2;
                stack.pop();
            }
        }
    }
    // Columns along the remaining ties: one past the furthest thing leading in.
    let mut column = vec![0_usize; things.len()];
    for _ in 0..things.len() {
        let mut moved = false;
        for &(n, from, to) in &edges {
            if closing.contains(&n) {
                continue;
            }
            let next = column[from] + 1;
            if column[to] < next {
                column[to] = next;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    let columns = column.iter().max().map_or(0, |c| c + 1);
    // Rows: each column in the order given, then sorted by where its neighbours sit.
    let mut rows: Vec<Vec<usize>> = vec![Vec::new(); columns];
    for (i, c) in column.iter().enumerate() {
        rows[*c].push(i);
    }
    let mut row = vec![0_usize; things.len()];
    let place = |rows: &Vec<Vec<usize>>, row: &mut Vec<usize>| {
        for list in rows {
            for (r, i) in list.iter().enumerate() {
                row[*i] = r;
            }
        }
    };
    place(&rows, &mut row);
    let mut before: Vec<Vec<usize>> = vec![Vec::new(); things.len()];
    let mut after: Vec<Vec<usize>> = vec![Vec::new(); things.len()];
    for &(_, from, to) in &edges {
        if column[from] < column[to] {
            before[to].push(from);
            after[from].push(to);
        }
    }
    for sweep in 0..SWEEPS {
        let down = sweep % 2 == 0;
        let order: Vec<usize> = if down {
            (1..columns).collect()
        } else {
            (0..columns.saturating_sub(1)).rev().collect()
        };
        for c in order {
            let near = if down { &before } else { &after };
            let mut keyed: Vec<(f64, usize, usize)> = rows[c]
                .iter()
                .enumerate()
                .map(|(r, &i)| {
                    let n = &near[i];
                    let at = if n.is_empty() {
                        r as f64
                    } else {
                        n.iter().map(|&j| row[j] as f64).sum::<f64>() / n.len() as f64
                    };
                    (at, r, i)
                })
                .collect();
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            rows[c] = keyed.into_iter().map(|(_, _, i)| i).collect();
            place(&rows, &mut row);
        }
    }
    let at = |n: usize, step: i64| -> Result<i64, Error> {
        i64::try_from(n)
            .ok()
            .and_then(|n| n.checked_mul(step))
            .and_then(|n| n.checked_add(settings.margin))
            .ok_or_else(|| refused("area width overflows grid"))
    };
    let mut xy = Vec::with_capacity(things.len());
    for i in 0..things.len() {
        xy.push((at(column[i], settings.column)?, at(row[i], settings.row)?));
    }
    let nodes = things
        .iter()
        .zip(&xy)
        .map(|(thing, &(x, y))| Node { id: thing.id, x, y })
        .collect();
    // Spread ties that share a gap across it.
    let mut channel_use: BTreeMap<(i64, bool), i64> = BTreeMap::new();
    let mut slot = |key: (i64, bool), width: i64| -> i64 {
        let used = channel_use.entry(key).or_insert(0);
        *used += 1;
        // Slots from the middle outwards: 0, +1, -1, +2, -2 ... of a quarter of the gap.
        let n = *used - 1;
        let step = (width / 4).max(1);
        let side = if n % 2 == 0 { 1 } else { -1 };
        (side * ((n + 1) / 2) * step / 2).clamp(-width / 2 + 1, width / 2 - 1)
    };
    let half_h = settings.node_height / 2;
    let mut paths = Vec::new();
    for &(n, from, to) in &edges {
        let (fx, fy) = xy[from];
        let (tx, ty) = xy[to];
        let start = [fx + settings.node_width, fy + half_h];
        let end = [tx, ty + half_h];
        let gap_after = |x: i64| x + settings.node_width + col_gap / 2;
        let gap_before = |x: i64| x - col_gap / 2;
        let mut points = vec![start];
        if column[to] == column[from] + 1 {
            if start[1] != end[1] {
                let x = gap_after(fx) + slot((gap_after(fx), true), col_gap);
                points.push([x, start[1]]);
                points.push([x, end[1]]);
            }
        } else {
            let lane_row = row[from].max(row[to]);
            let lane = at(lane_row, settings.row)? + settings.node_height + row_gap / 2;
            let lane = lane + slot((lane, false), row_gap);
            let out = gap_after(fx) + slot((gap_after(fx), true), col_gap);
            let back = gap_before(tx) + slot((gap_before(tx), true), col_gap);
            points.push([out, start[1]]);
            points.push([out, lane]);
            points.push([back, lane]);
            points.push([back, end[1]]);
        }
        points.push(end);
        paths.push(Path {
            tie: n,
            x1: start[0],
            x2: end[0],
            y1: start[1],
            y2: end[1],
            detour: column[to] != column[from] + 1,
            elbow: points.len() > 2,
            points,
        });
    }
    Ok(Arranged {
        nodes,
        paths,
        frame: None,
        unplaced: Vec::new(),
    })
}
