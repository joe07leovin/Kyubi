//! Committed TestBackend snapshots include both text and every cell's style.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use kyubi_context::{mapping_review::ReviewSession, mapping_rules::RawMappingRow};
use kyubi_tui::{App, app::Screen, render::plain_text};
use ratatui::{
    Terminal,
    backend::TestBackend,
    buffer::Buffer,
    style::{Color, Modifier},
};
use std::path::PathBuf;
#[path = "support/screen_snapshot.rs"]
mod screen_snapshot;
use screen_snapshot::snapshot;

fn app() -> App {
    let rows = [
        ("suggested", "High", "TK-201温度", "level", "salts"),
        ("suggested", "Medium", "TK-201", "temperature", "salts"),
        ("confirmed", "High", "P-101", "speed", "mixing"),
        ("ignore", "Low", "AG-42", "speed", "mixing"),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (status, conf, equipment, signal, area))| {
        RawMappingRow {
            row: i + 1,
            device: "PLC1".into(),
            address: format!("nsu=urn:plant;s={equipment}.{signal}"),
            equipment: equipment.into(),
            signal: signal.into(),
            status: status.into(),
            equipment_class: "tank".into(),
            confidence: conf.into(),
            confidence_reason: "Name and unit match".into(),
            reason: "Pattern match".into(),
            ..RawMappingRow::default()
        }
        .with_cells([
            ("site", "Site1".into()),
            ("area", area.into()),
            ("unit", "u200".into()),
        ])
    })
    .collect();
    let mut app = App::new(ReviewSession::new(rows, vec![], schema_fixture::schema()));
    app.ctx.draft_path = PathBuf::from("plant-review.csv");
    app.no_color = false;
    app.utf8 = true;
    app.session.entries_mut()[0].row.uom = "°C".into();
    app
}

fn render(app: &mut App, width: u16, height: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| app.render(f)).unwrap();
    terminal.backend().buffer().clone()
}

#[test]
fn committed_list_filter_help_and_monochrome_snapshots() {
    for (width, height) in [(80, 24), (160, 50)] {
        for screen in ["list", "filter", "help"] {
            let mut app = app();
            if screen == "filter" {
                app.screen = Screen::Filter {
                    draft_status: Some(kyubi_context::mapping_rules::MappingStatus::Suggested),
                    draft_confidence: None,
                    draft_equipment: String::new(),
                    draft_cells: vec![("area".into(), "salts".into())],
                    draft_text: String::new(),
                    field: 0,
                };
            }
            app.help_visible = screen == "help";
            assert_snapshot(
                &format!("{screen}-{width}x{height}.snap"),
                &render(&mut app, width, height),
            );
        }
    }
    let mut app = app();
    app.no_color = true;
    assert_snapshot("list-no-color-80x24.snap", &render(&mut app, 80, 24));
}

fn assert_snapshot(name: &str, buffer: &Buffer) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(name);
    let actual = snapshot(buffer);
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &actual).unwrap();
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("missing snapshot {}", path.display()));
    assert_eq!(actual, expected, "snapshot {}", path.display());
}

fn find(buffer: &Buffer, text: &str, from_y: u16) -> (u16, u16) {
    for y in from_y..buffer.area.height {
        for x in 0..buffer.area.width {
            let line: String = (x..buffer.area.width)
                .map(|xx| buffer.cell((xx, y)).unwrap().symbol())
                .collect();
            if line.starts_with(text) {
                return (x, y);
            }
        }
    }
    panic!("not found: {text}\n{}", plain_text(buffer));
}

#[test]
fn cells_keep_status_confidence_edit_and_selection_styles() {
    let mut app = app();
    let buffer = render(&mut app, 160, 50);
    for (text, colour) in [
        (
            "✓ Yes",
            kyubi_tui::theme::Theme::new(false, true)
                .success()
                .fg
                .unwrap(),
        ),
        (
            "✗ No",
            kyubi_tui::theme::Theme::new(false, true)
                .failure()
                .fg
                .unwrap(),
        ),
        (
            "? Not sure",
            kyubi_tui::theme::Theme::new(false, true)
                .warning()
                .fg
                .unwrap(),
        ),
        (
            "High",
            kyubi_tui::theme::Theme::new(false, true)
                .success()
                .fg
                .unwrap(),
        ),
        (
            "Medium",
            kyubi_tui::theme::Theme::new(false, true)
                .warning()
                .fg
                .unwrap(),
        ),
        (
            "Low",
            kyubi_tui::theme::Theme::new(false, true)
                .failure()
                .fg
                .unwrap(),
        ),
        (
            "edited",
            kyubi_tui::theme::Theme::new(false, true)
                .accent()
                .fg
                .unwrap(),
        ),
    ] {
        let at = find(&buffer, text, 5);
        assert_eq!(buffer.cell(at).unwrap().fg, colour, "{text}");
    }
    let first = buffer.cell((1, 5)).unwrap();
    assert!(first.modifier.contains(Modifier::REVERSED));
    assert!(
        buffer
            .cell((1, 49))
            .unwrap()
            .modifier
            .contains(Modifier::BOLD)
    );
    let move_at = find(&buffer, "move", 49);
    assert!(
        buffer
            .cell(move_at)
            .unwrap()
            .modifier
            .contains(Modifier::DIM)
    );
    let header = buffer.cell((1, 3)).unwrap();
    assert_eq!(
        header.fg,
        kyubi_tui::theme::Theme::new(false, true)
            .accent()
            .fg
            .unwrap()
    );
    assert!(header.modifier.contains(Modifier::BOLD));
}

#[test]
fn monochrome_and_non_utf8_keep_emphasis_without_any_colour() {
    for utf8 in [true, false] {
        let mut app = app();
        app.no_color = true;
        app.utf8 = utf8;
        let buffer = render(&mut app, 80, 24);
        for cell in &buffer.content {
            assert_eq!(cell.fg, Color::Reset);
            assert_eq!(cell.bg, Color::Reset);
        }
        assert!(
            buffer
                .cell((1, 5))
                .unwrap()
                .modifier
                .contains(Modifier::REVERSED)
        );
        assert!(
            buffer
                .cell((1, 23))
                .unwrap()
                .modifier
                .contains(Modifier::BOLD)
        );
        if !utf8 {
            let text = plain_text(&buffer);
            assert!(
                text.contains("[Y] Yes")
                    && text.contains("[N] No")
                    && text.contains("[?] Not sure")
            );
            assert!(text.contains('+'));
        }
    }
}

#[test]
fn header_counts_labels_and_responsive_columns_are_consistent() {
    let mut app = app();
    let buffer = render(&mut app, 160, 50);
    let text = plain_text(&buffer);
    assert!(text.contains("Kyubi  Mapping review  plant-review.csv"));
    assert!(text.contains("row 1 of 4"));
    assert!(text.contains("Yes 1 | No 1 | Not sure 2 | edited 1"));
    for label in [
        "Source",
        "Equipment",
        "Signal",
        "Area",
        "Process unit",
        "Class",
        "Site",
        "UoM",
        "SOURCE",
        "MAPPED CONTEXT",
        "REVIEW EVIDENCE",
    ] {
        assert!(text.contains(label), "{label}");
    }
    for old in [
        "KOKONOE",
        "Sources > Mapping",
        "suggested",
        "approved",
        "ignored",
        "pending",
        "(step 2 of 10)",
    ] {
        assert!(!text.contains(old), "{old}");
    }
    assert!(text.contains("Draft not saved"));
    let small = render(&mut app, 80, 24);
    let text = plain_text(&small);
    assert!(text.contains("Process unit"));
    assert!(!text.lines().nth(3).unwrap().contains("Class"));
    assert!(text.lines().nth(4).unwrap().contains('─'));
}

#[test]
fn resizing_empty_filters_and_diagnostics_remain_readable() {
    let mut app = app();
    app.list_cursor = 3;
    let small = render(&mut app, 80, 10);
    assert!(app.scroll_offset > 0);
    assert!(plain_text(&small).contains("AG-42"));
    app.filter.text = Some("absent-tag".into());
    assert!(plain_text(&render(&mut app, 80, 24)).contains("No matching tags"));
    app.status_message = Some("warning: draft changed".into());
    assert_eq!(
        render(&mut app, 80, 24).cell((0, 22)).unwrap().fg,
        kyubi_tui::theme::Theme::new(false, true)
            .warning()
            .fg
            .unwrap()
    );
    app.status_message = Some("Apply failed: stale base".into());
    assert_eq!(
        render(&mut app, 80, 24).cell((0, 22)).unwrap().fg,
        kyubi_tui::theme::Theme::new(false, true)
            .failure()
            .fg
            .unwrap()
    );
}

#[test]
fn review_column_labels_and_responsive_visibility_come_from_the_captured_pack() {
    use kyubi_context::schema_pack::ReviewColumn;
    use std::num::NonZeroUsize;
    let mut app = app();
    let mut pack = schema_fixture::engine(&["isa95"]).pack;
    pack.review_columns = vec![
        ReviewColumn {
            field: "equipment".into(),
            header: "Owning machine".into(),
            width: NonZeroUsize::new(20).unwrap(),
            wide: false,
        },
        ReviewColumn {
            field: "signal".into(),
            header: "Observed point".into(),
            width: NonZeroUsize::new(20).unwrap(),
            wide: true,
        },
    ];
    let rows = app
        .session
        .entries()
        .iter()
        .map(|entry| entry.row.clone())
        .collect();
    app.session = ReviewSession::new(rows, vec![], schema_fixture::schema().bind(&pack));
    let small = plain_text(&render(&mut app, 80, 24));
    assert!(small.contains("Owning machine") && small.contains("TK-201"));
    assert!(!small.contains("Observed point"));
    let wide = plain_text(&render(&mut app, 160, 50));
    assert!(wide.contains("Owning machine") && wide.contains("Observed point"));
}

#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
