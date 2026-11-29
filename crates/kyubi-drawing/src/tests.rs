use super::*;

const SETTINGS: Settings = Settings {
    column: 226,
    row: 90,
    node_width: 120,
    node_height: 80,
    margin: 35,
    label: 0,
    label_width: 0,
    sweeps: 3,
    span: Some(640),
};

fn sheet(x: i128, y: i128) -> Placed {
    Placed {
        frame: ("version".into(), "plan".into()),
        offset: [x, y],
        size: [200_000, 120_000],
    }
}

#[test]
fn a_placed_group_follows_its_sheet_and_moving_one_thing_moves_only_it() {
    let (a, b) = (sheet(22_000, 46_000), sheet(68_000, 97_000));
    let things = [
        Thing {
            id: "a",
            placed: Some(&a),
        },
        Thing {
            id: "b",
            placed: Some(&b),
        },
        Thing {
            id: "c",
            placed: None,
        },
    ];
    let ties = [Tie { from: "a", to: "b" }];
    let before = arrange(&things, &ties, SETTINGS).unwrap();
    assert_eq!((before.nodes[0].x, before.nodes[0].y), (105, 182));
    assert_eq!(before.unplaced, ["c"]);
    // Not guessed into the picture, but drawn: in a row below the sheet.
    let c = before.nodes.iter().find(|n| n.id == "c").unwrap();
    assert_eq!(
        (c.x, c.y),
        (
            SETTINGS.margin,
            SETTINGS.margin + SETTINGS.span.unwrap() + SETTINGS.row
        )
    );
    assert_eq!(before.frame, Some(&("version".into(), "plan".into())));
    assert!(before.paths[0].elbow && !before.paths[0].detour);
    assert_eq!(before.paths[0].y2, 385);
    assert_eq!(before, arrange(&things, &ties, SETTINGS).unwrap());
    let moved = sheet(100_000, 27_000);
    let after = arrange(
        &[
            things[0],
            Thing {
                id: "b",
                placed: Some(&moved),
            },
            things[2],
        ],
        &ties,
        SETTINGS,
    )
    .unwrap();
    assert_eq!(before.nodes[0], after.nodes[0]);
    assert_ne!(before.nodes[1].y, after.nodes[1].y);
}

#[test]
fn an_unplaced_group_is_one_row_and_a_backward_or_long_tie_goes_around() {
    let things = ["a", "b", "c"].map(|id| Thing { id, placed: None });
    let ties = [
        Tie { from: "a", to: "b" },
        Tie { from: "c", to: "a" },
        Tie { from: "a", to: "c" },
        Tie {
            from: "a",
            to: "elsewhere",
        },
    ];
    let drawn = arrange(&things, &ties, SETTINGS).unwrap();
    assert_eq!(
        drawn.nodes.iter().map(|n| (n.x, n.y)).collect::<Vec<_>>(),
        [(35, 90), (261, 90), (487, 90)]
    );
    assert_eq!(drawn.frame, None);
    let detours: Vec<_> = drawn.paths.iter().map(|p| (p.tie, p.detour)).collect();
    // The tie to something not drawn has no path; its place in the given ties is kept.
    assert_eq!(detours, [(0, false), (1, true), (2, true)]);
}

#[test]
fn two_sheets_in_one_group_and_hostile_sizes_are_refused_with_the_reason() {
    let mut other = sheet(1, 1);
    other.frame.1 = "another".into();
    let first = sheet(1, 1);
    let two = [
        Thing {
            id: "a",
            placed: Some(&first),
        },
        Thing {
            id: "b",
            placed: Some(&other),
        },
    ];
    assert_eq!(arrange(&two, &[], SETTINGS), Err(Error::Frames));
    let flat = Placed {
        size: [0, 10],
        ..sheet(1, 1)
    };
    let one = [Thing {
        id: "a",
        placed: Some(&flat),
    }];
    assert_eq!(
        arrange(&one, &[], SETTINGS),
        Err(Error::Refused("invalid drawing frame".into()))
    );
    let no_span = Settings {
        span: None,
        ..SETTINGS
    };
    let placed = sheet(1, 1);
    assert!(
        arrange(
            &[Thing {
                id: "a",
                placed: Some(&placed)
            }],
            &[],
            no_span
        )
        .is_err()
    );
    let huge = Placed {
        offset: [i128::MAX, 0],
        ..sheet(1, 1)
    };
    assert_eq!(
        arrange(
            &[Thing {
                id: "a",
                placed: Some(&huge)
            }],
            &[],
            SETTINGS
        ),
        Err(Error::Refused("drawing scale overflow".into()))
    );
    let wide = Settings {
        column: i64::MAX,
        ..SETTINGS
    };
    let row = ["a", "b"].map(|id| Thing { id, placed: None });
    assert_eq!(
        arrange(&row, &[], wide),
        Err(Error::Refused("area width overflows grid".into()))
    );
}

fn layered(things: &[Thing<'_>], ties: &[Tie<'_>]) -> Arranged<'static> {
    let owned: Vec<Thing<'static>> = things
        .iter()
        .map(|t| Thing {
            id: Box::leak(t.id.to_owned().into_boxed_str()),
            placed: None,
        })
        .collect();
    arrange_as(Arrangement::Layered, &owned, ties, SETTINGS).unwrap()
}

/// Every tie runs in straight pieces that turn at right angles and pass through no thing,
/// apart from leaving its own start and entering its own end.
fn check_routes(drawn: &Arranged<'_>, ties: &[Tie<'_>]) {
    let boxes: Vec<_> = drawn
        .nodes
        .iter()
        .map(|n| {
            (
                n.id,
                n.x,
                n.y,
                n.x + SETTINGS.node_width,
                n.y + SETTINGS.node_height,
            )
        })
        .collect();
    for path in &drawn.paths {
        let tie = ties[path.tie];
        assert!(path.points.len() >= 2);
        for pair in path.points.windows(2) {
            let ([ax, ay], [bx, by]) = (pair[0], pair[1]);
            assert!(ax == bx || ay == by, "a slanted piece in {tie:?}");
            for &(id, left, top, right, bottom) in &boxes {
                let (lo_x, hi_x) = (ax.min(bx), ax.max(bx));
                let (lo_y, hi_y) = (ay.min(by), ay.max(by));
                let inside = lo_x < right && hi_x > left && lo_y < bottom && hi_y > top;
                assert!(!inside, "{tie:?} crosses {id}");
            }
        }
    }
}

#[test]
fn a_layered_group_reads_along_its_ties_and_no_tie_crosses_a_thing() {
    let ties = [
        Tie {
            from: "well",
            to: "pump",
        },
        Tie {
            from: "pump",
            to: "tank",
        },
        Tie {
            from: "spare",
            to: "tank",
        },
        Tie {
            from: "tank",
            to: "filter",
        },
        Tie {
            from: "well",
            to: "filter",
        },
        Tie {
            from: "filter",
            to: "well",
        },
    ];
    let things = ["well", "pump", "tank", "spare", "filter"].map(|id| Thing { id, placed: None });
    let drawn = layered(&things, &ties);
    let x = |id: &str| drawn.nodes.iter().find(|n| n.id == id).unwrap().x;
    assert!(x("well") < x("pump") && x("pump") < x("tank") && x("tank") < x("filter"));
    assert_eq!(x("spare"), x("well"));
    assert_eq!(drawn.paths.len(), ties.len());
    check_routes(&drawn, &ties);
    // A tie running back into the first column turns inside the drawing.
    assert!(
        drawn
            .paths
            .iter()
            .flat_map(|p| &p.points)
            .all(|[x, y]| *x >= 0 && *y >= 0)
    );
    // The same input, the same picture.
    assert_eq!(drawn, layered(&things, &ties));
}

#[test]
fn a_loop_a_tie_to_itself_and_a_tie_to_nothing_are_drawn_or_left_out_never_a_crash() {
    let ties = [
        Tie { from: "a", to: "b" },
        Tie { from: "b", to: "c" },
        Tie { from: "c", to: "a" },
        Tie { from: "a", to: "a" },
        Tie {
            from: "a",
            to: "elsewhere",
        },
    ];
    let things = ["a", "b", "c"].map(|id| Thing { id, placed: None });
    let drawn = layered(&things, &ties);
    assert_eq!(drawn.paths.len(), 3);
    check_routes(&drawn, &ties);
}

#[test]
fn a_placed_group_keeps_its_sheet_even_when_layered_is_asked() {
    let a = sheet(10_000, 10_000);
    let things = [
        Thing {
            id: "a",
            placed: Some(&a),
        },
        Thing {
            id: "b",
            placed: None,
        },
    ];
    let drawn = arrange_as(Arrangement::Layered, &things, &[], SETTINGS).unwrap();
    assert_eq!(drawn.unplaced, ["b"]);
}

#[test]
fn layered_needs_room_between_things() {
    let tight = Settings {
        column: 120,
        ..SETTINGS
    };
    let things = ["a", "b"].map(|id| Thing { id, placed: None });
    assert!(
        arrange_as(
            Arrangement::Layered,
            &things,
            &[Tie { from: "a", to: "b" }],
            tight
        )
        .is_err()
    );
}

#[test]
fn a_large_layered_group_stays_bounded() {
    let ids: Vec<String> = (0..2_000).map(|n| format!("t{n}")).collect();
    let things: Vec<_> = ids.iter().map(|id| Thing { id, placed: None }).collect();
    // A tree: each thing feeds two others, then some ties back.
    let mut ties: Vec<Tie<'_>> = (1..ids.len())
        .map(|n| Tie {
            from: &ids[(n - 1) / 2],
            to: &ids[n],
        })
        .collect();
    ties.extend((0..500).map(|n| Tie {
        from: &ids[ids.len() - 1 - n],
        to: &ids[n],
    }));
    let started = std::time::Instant::now();
    let drawn = arrange_as(Arrangement::Layered, &things, &ties, SETTINGS).unwrap();
    assert_eq!(drawn.paths.len(), ties.len());
    // A loose bound for a debug build on a shared machine: it states the scale, not a target.
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
}

#[test]
fn a_large_group_stays_linear() {
    let ids: Vec<String> = (0..5_000).map(|n| format!("t{n}")).collect();
    let things: Vec<_> = ids.iter().map(|id| Thing { id, placed: None }).collect();
    let ties: Vec<_> = ids
        .windows(2)
        .cycle()
        .take(20_000)
        .map(|pair| Tie {
            from: &pair[0],
            to: &pair[1],
        })
        .collect();
    let started = std::time::Instant::now();
    let drawn = arrange(&things, &ties, SETTINGS).unwrap();
    assert_eq!((drawn.nodes.len(), drawn.paths.len()), (5_000, 20_000));
    // A loose bound for a debug build on a shared machine: it states the scale, not a target.
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}
