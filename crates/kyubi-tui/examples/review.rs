//! Example: launch the mapping review TUI with ~200 generated rows.
//!
//! Run with: `cargo run -p kyubi-tui --example review`

use kyubi_context::mapping_review::ReviewSession;
use kyubi_context::mapping_rules::RawMappingRow;

fn main() -> std::io::Result<()> {
    let rows = generate_rows(200);
    let session = ReviewSession::new(rows, vec![], schema_fixture::schema());
    if std::env::args().any(|arg| arg == "--dump") {
        return dump(session);
    }
    kyubi_tui::run(session)
}

fn dump(session: ReviewSession) -> std::io::Result<()> {
    use kyubi_tui::{App, app::Screen};
    use ratatui::{Terminal, backend::TestBackend};
    let mut app = App::new(session);
    for (width, height) in [(80, 24), (160, 50)] {
        for screen in ["list", "filter", "help", "detail", "confirm"] {
            app.help_visible = screen == "help";
            app.screen = match screen {
                "filter" => Screen::Filter {
                    draft_status: None,
                    draft_confidence: None,
                    draft_equipment: String::new(),
                    draft_cells: schema_fixture::schema()
                        .edit_fields()
                        .iter()
                        .map(|field| (field.clone(), String::new()))
                        .collect(),
                    draft_text: String::new(),
                    field: 0,
                },
                "detail" => Screen::Detail {
                    session_idx: 0,
                    field: 0,
                    editing: false,
                    edit_buf: String::new(),
                },
                "confirm" => Screen::Confirm {
                    text: "Example only: no mapping store configured.\nApply? [y/n]".into(),
                },
                _ => Screen::List,
            };
            let mut terminal = Terminal::new(TestBackend::new(width, height))
                .unwrap_or_else(|never| match never {});
            terminal
                .draw(|frame| app.render(frame))
                .unwrap_or_else(|never| match never {});
            println!("--- {screen} {width}x{height} (generated example tags) ---");
            print!(
                "{}",
                kyubi_tui::render::plain_text(terminal.backend().buffer())
            );
        }
    }
    Ok(())
}

fn generate_rows(n: usize) -> Vec<RawMappingRow> {
    let classes = ["tank", "pump", "reactor", "agitator", "valve"];
    let areas = ["salts", "mixing", "reaction"];
    let signals = ["level", "temp", "speed", "pressure", "flow"];
    let confidences = ["High", "Medium", "Low"];
    let statuses = ["suggested", "suggested", "suggested", "confirmed", "ignore"];
    let devices = ["PLC1", "PLC2", "PLC3"];
    let units = ["T101", "P201", "R301", "AG42", "V501"];

    (1..=n)
        .map(|i| {
            let cls = classes[i % classes.len()];
            let area = areas[i % areas.len()];
            let sig = signals[i % signals.len()];
            let conf = confidences[i % confidences.len()];
            let status = statuses[i % statuses.len()];
            let device = devices[i % devices.len()];
            let unit = units[i % units.len()];
            let equip = format!("{}-{:03}", cls[..2].to_uppercase(), i);
            let address = format!("{unit}.{}", sig.to_uppercase());

            RawMappingRow {
                slot_aliases: Default::default(),
                row: i,
                device: device.to_owned(),
                address: address.clone(),
                equipment: equip.clone(),
                signal: sig.to_owned(),
                uom: if sig == "temp" {
                    "°C".to_owned()
                } else {
                    String::new()
                },
                uom_ucum: String::new(),
                min: String::new(),
                max: String::new(),
                status: status.to_owned(),
                tag_name: address.clone(),
                display_name: address,
                equipment_class: cls.to_owned(),
                signal_property: String::new(),
                reason: format!("Pattern match #{i}"),
                guessed: String::new(),
                not_found: String::new(),
                confidence: conf.to_owned(),
                confidence_reason: format!("All fields matched for row {i}"),
                cells: Default::default(),
                extra: vec![],
            }
            .with_cells([
                ("site", "Site1".to_owned()),
                ("area", area.to_owned()),
                ("unit", unit.to_owned()),
                ("batch_role", String::new()),
            ])
        })
        .collect()
}

#[path = "../../kyubi-context/tests/support/schema.rs"]
mod schema_fixture;
