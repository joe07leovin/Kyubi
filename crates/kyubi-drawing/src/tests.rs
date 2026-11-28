use super::*;

const SETTINGS: Settings = Settings {
    column: 226,
    row: 90,
    node_width: 120,
    node_height: 80,
    margin: 35,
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
