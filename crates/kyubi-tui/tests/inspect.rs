//! Inspect page, follow, links and immutable UI snapshots.
#![allow(clippy::unwrap_used)]
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use kyubi_adapter_contract::inspect::*;
use kyubi_core::*;
use kyubi_tui::{
    inspect::{InspectApp, Reply},
    render::plain_text,
    theme::Theme,
};
use ratatui::{Terminal, backend::TestBackend, buffer::Buffer};
#[path = "support/screen_snapshot.rs"]
mod screen_snapshot;
fn key(c: KeyCode) -> KeyEvent {
    KeyEvent::new(c, KeyModifiers::NONE)
}
fn page() -> Page {
    let log = LogId::raw(EdgeId::new("batch-demo").unwrap());
    Page {
        log: log.clone(),
        records: (1..=4)
            .map(|n| Evidence {
                reference: RecordRef {
                    log: log.clone(),
                    seq: SeqId::new(n).unwrap(),
                },
                hash: Hash32::from_bytes([n as u8; 32]),
                previous: Hash32::from_bytes([0; 32]),
                kind: Kind::Code(RecordType::RawPayload.code()),
                at: Some(TimestampMs::new(n as i64 * 1000)),
                device: Some("plc-a".into()),
                channel: Some("channel-a".into()),
                command: None,
                business: None,
                summary: "plc-a / nsu=urn:test;s=Level".into(),
                details: vec![
                    ("Encoding".into(), "F64Be".into()),
                    (
                        "Payload preview (first 256 bytes)".into(),
                        "4014000000000000".into(),
                    ),
                ],
                links: vec![RecordRef {
                    log: LogId::mapping(log.edge.clone()),
                    seq: SeqId::FIRST,
                }],
            })
            .collect(),
        head: Some(SeqId::new(4).unwrap()),
        through: Some(SeqId::new(4).unwrap()),
        more: false,
    }
}
fn app(theme: Theme) -> InspectApp {
    let mut app = InspectApp::new(theme);
    let (id, _) = app.take_work().unwrap();
    app.receive(id, Ok(Reply::Page(page())));
    app
}
fn render(app: &InspectApp, w: u16, h: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
    terminal.draw(|f| app.render(f)).unwrap();
    terminal.backend().buffer().clone()
}
#[test]
fn committed_inspect_styles_and_overlays() {
    for (w, h) in [(80, 24), (160, 50)] {
        for screen in ["timeline", "details", "help"] {
            let mut app = app(Theme::new(false, true));
            if screen == "details" {
                app.key(key(KeyCode::Char('i')));
            }
            if screen == "help" {
                app.key(key(KeyCode::Char('?')));
            }
            let buffer = render(&app, w, h);
            let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/snapshots")
                .join(format!("inspect-{screen}-{w}x{h}.snap"));
            let actual = screen_snapshot::snapshot(&buffer);
            if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
                std::fs::write(&path, &actual).unwrap();
            }
            assert_eq!(actual, std::fs::read_to_string(path).unwrap());
        }
    }
    let buffer = render(&app(Theme::new(false, false)), 80, 24);
    assert!(plain_text(&buffer).is_ascii());
    assert!(
        buffer
            .content
            .iter()
            .all(|c| c.fg == ratatui::style::Color::Reset && c.bg == ratatui::style::Color::Reset)
    );
}
#[test]
fn paused_head_does_not_move_selection_and_follow_pauses_on_inspection() {
    let mut app = app(Theme::new(false, true));
    app.key(key(KeyCode::Down));
    let before = plain_text(&render(&app, 160, 50));
    assert!(before.contains("raw#2"));
    app.poll_head();
    let (id, _) = app.take_work().unwrap();
    app.receive(id, Ok(Reply::Head(Some(SeqId::new(9).unwrap()))));
    let text = plain_text(&render(&app, 160, 50));
    assert!(text.contains("raw#2"));
    assert!(text.contains("5 new records"));
    app.key(key(KeyCode::Char('f')));
    app.key(key(KeyCode::Char('i')));
    assert!(plain_text(&render(&app, 80, 24)).contains("Paused"));
}

#[test]
fn business_scans_empty_windows_until_it_finds_records() {
    let mut app = InspectApp::business(Theme::new(false, true));
    assert!(plain_text(&render(&app, 80, 24)).contains("Loading evidence"));
    let mut empty = page();
    empty.records.clear();
    empty.head = SeqId::new(1500).ok();
    empty.more = true;

    for (after, through) in [(None, 500), (SeqId::new(500).ok(), 1000)] {
        let (generation, job) = app.take_work().unwrap();
        let kyubi_tui::inspect::Job::Page(request) = job else {
            panic!("expected a page request");
        };
        assert_eq!(request.after, after);
        assert_eq!(request.query, "kind:businessobservation");
        assert!(plain_text(&render(&app, 80, 24)).contains("Loading evidence"));
        empty.through = SeqId::new(through).ok();
        app.receive(generation, Ok(Reply::Page(empty.clone())));
    }

    let (generation, job) = app.take_work().unwrap();
    let kyubi_tui::inspect::Job::Page(request) = job else {
        panic!("expected a page request");
    };
    assert_eq!(request.after, SeqId::new(1000).ok());
    let mut found = empty;
    found.records = vec![page().records.remove(0)];
    found.records[0].reference.seq = SeqId::new(1100).unwrap();
    found.records[0].kind = Kind::of("BusinessObservation", 1).unwrap();
    found.records[0].summary = "Corrective work order".into();
    found.through = found.head;
    found.more = false;
    app.receive(generation, Ok(Reply::Page(found)));

    assert!(app.take_work().is_none());
    let screen = plain_text(&render(&app, 160, 50));
    assert!(screen.contains("Corrective work order"));
    assert!(!screen.contains("Loading evidence"));
}
#[test]
fn links_keep_chain_identity_missing_data_is_not_corruption_and_stale_replies_are_ignored() {
    let mut app = app(Theme::new(false, true));
    app.key(key(KeyCode::Char('l')));
    let (id, job) = app.take_work().unwrap();
    let kyubi_tui::inspect::Job::Page(request) = job else {
        panic!()
    };
    assert_eq!(request.expected.unwrap().kind, LogKind::Mapping);
    app.receive(
        id,
        Err(InspectError::Unavailable("mapping not present".into())),
    );
    assert!(plain_text(&render(&app, 160, 50)).contains("Unavailable"));
    app.key(key(KeyCode::Right));
    let (id, _) = app.take_work().unwrap();
    app.key(key(KeyCode::Right));
    app.receive(id, Ok(Reply::Page(page())));
    assert!(
        app.take_work().is_some(),
        "newer requested log must still be read"
    );
}

#[test]
fn inspection_snapshot_changes_page_guard_query_input_and_labels_together() {
    let policy = kyubi_adapter_contract::configuration::InspectionPolicy {
        page_records: std::num::NonZeroUsize::new(3).unwrap(),
        query_max_bytes: std::num::NonZeroUsize::new(2).unwrap(),
        payload_hex_preview_bytes: std::num::NonZeroUsize::new(7).unwrap(),
        ..Default::default()
    };
    let mut browser = InspectApp::new(Theme::new(false, true)).with_policy(policy);
    let (id, _) = browser.take_work().unwrap();
    browser.receive(id, Ok(Reply::Page(page())));
    assert!(plain_text(&render(&browser, 160, 50)).contains("Read failed"));
    let mut browser = InspectApp::new(Theme::new(false, true)).with_policy(policy);
    let (id, _) = browser.take_work().unwrap();
    let mut allowed = page();
    allowed.records.truncate(3);
    browser.receive(id, Ok(Reply::Page(allowed)));
    assert!(plain_text(&render(&browser, 160, 50)).contains("at most 3 matches"));
    browser.key(key(KeyCode::Char('/')));
    for c in ['é', 'x'] {
        browser.key(key(KeyCode::Char(c)));
    }
    browser.key(key(KeyCode::Enter));
    let (_, job) = browser.take_work().unwrap();
    let kyubi_tui::inspect::Job::Page(request) = job else {
        panic!("page expected")
    };
    assert_eq!(request.query, "é");
    browser.key(key(KeyCode::Char('?')));
    assert!(plain_text(&render(&browser, 160, 50)).contains("first 7 bytes"));
}
