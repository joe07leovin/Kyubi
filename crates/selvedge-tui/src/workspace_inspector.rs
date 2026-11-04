//! Tabbed signal inspection. No live reads, review answers or source changes.
use crate::{theme::Theme, workspace::WorkspaceApp, workspace_render::panel};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Modifier,
    text::{Line, Span, Text},
    widgets::{Padding, Paragraph, Wrap},
};
use selvedge_core::mapping_workspace::SignalKey;

/// The inspector separates semantic meaning, source identity and review decisions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum InspectorTab {
    /// Equipment and signal meaning, with its place in the plant.
    #[default]
    Meaning,
    /// Stable source identity and metadata provenance.
    Source,
    /// Collection, mapping answer and confidence explanations.
    Review,
}
impl InspectorTab {
    /// Next inspector page without changing the focused signal.
    pub fn next(self) -> Self {
        match self {
            Self::Meaning => Self::Source,
            Self::Source => Self::Review,
            Self::Review => Self::Meaning,
        }
    }
    /// Previous inspector page without changing the focused signal.
    pub fn previous(self) -> Self {
        match self {
            Self::Meaning => Self::Review,
            Self::Source => Self::Meaning,
            Self::Review => Self::Source,
        }
    }
}
pub(crate) fn render(
    frame: &mut Frame,
    area: Rect,
    app: &WorkspaceApp,
    t: Theme,
    expanded: bool,
    scroll: u16,
) {
    let block = panel(
        if expanded {
            "Signal details   Left/Right tabs   Esc back"
        } else {
            "Inspector   [ ] tabs   i expand"
        },
        t,
    )
    .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let parts = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .split(inner);
    let mut tabs = Vec::new();
    for (i, (page, label)) in [
        (InspectorTab::Meaning, "Meaning"),
        (InspectorTab::Source, "Source"),
        (InspectorTab::Review, "Review"),
    ]
    .into_iter()
    .enumerate()
    {
        if i > 0 {
            tabs.push(Span::raw("  "));
        }
        tabs.push(Span::styled(
            label,
            if page == app.inspector_tab {
                t.accent()
                    .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else {
                t.dim()
            },
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(tabs)), parts[0]);
    let view = app.view();
    let entry = app.draft.as_ref().and_then(|w| {
        view.get(app.cursor)
            .map(|index| &w.review().entries()[*index])
    });
    let Some(entry) = entry else {
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled(
                    app.connections
                        .get(app.connection)
                        .map(|c| c.id.to_string())
                        .unwrap_or_else(|| "No connection configured".into()),
                    t.heading(),
                ),
                Line::styled(
                    if app.draft.is_some() {
                        "No signals match this view"
                    } else {
                        "Not browsed. Enter discovers signals."
                    },
                    t.dim(),
                ),
            ])
            .wrap(Wrap { trim: false }),
            parts[2],
        );
        return;
    };
    let r = &entry.row;
    let compact = !expanded && parts[2].height < 10;
    let value = |s: &str| {
        if s.is_empty() {
            t.empty().to_owned()
        } else {
            s.to_owned()
        }
    };
    let fact = |label: &str, v: &str| {
        Line::from(vec![
            Span::styled(format!("{label:<14}  "), t.dim()),
            Span::raw(value(v)),
        ])
    };
    let key = SignalKey::of_row(r).ok();
    let w = app.draft.as_ref();
    let collected = w.zip(key.as_ref()).is_some_and(|(w, k)| w.is_collected(k));
    let observed = w
        .zip(key.as_ref())
        .is_some_and(|(w, k)| w.was_discovered(k));
    let mut lines = vec![];
    match app.inspector_tab {
        InspectorTab::Meaning => {
            lines.push(Line::styled(
                t.fit(
                    &format!("{} / {}", value(&r.equipment), r.signal),
                    parts[2].width as usize,
                ),
                t.heading(),
            ));
            if compact {
                lines.push(Line::raw(format!(
                    "Class: {}   Measurement: {} [{}]",
                    value(&r.equipment_class),
                    value(&r.signal_property),
                    value(&r.uom)
                )));
                lines.push(Line::styled(
                    t.fit(
                        &format!("{} / {} / {}", r.site, r.area, r.unit),
                        parts[2].width as usize,
                    ),
                    t.dim(),
                ));
            } else {
                lines.extend([
                    Line::raw(""),
                    fact("Class", &r.equipment_class),
                    fact("Measurement", &r.signal_property),
                    fact("UoM", &r.uom),
                    fact("Range", &format!("{} to {}", value(&r.min), value(&r.max))),
                    fact("Batch role", &r.batch_role),
                    Line::raw(""),
                    fact("Site", &r.site),
                    fact("Area", &r.area),
                    fact("Process unit", &r.unit),
                ]);
            }
        }
        InspectorTab::Source => {
            lines.extend([fact("Connection", &r.device), Line::raw(r.address.clone())]);
            if !compact {
                lines.extend([
                    Line::raw(""),
                    fact(
                        "Metadata",
                        if observed {
                            "Observed in browse snapshot"
                        } else {
                            "Cached; not seen in this browse"
                        },
                    ),
                    Line::raw("Live values are not observed in this workspace."),
                ]);
            }
        }
        InspectorTab::Review => {
            lines.push(Line::from(vec![
                Span::styled(format!("{:<14}  ", "Mapping"), t.dim()),
                Span::styled(t.status_text(entry.status()), t.status(entry.status())),
                Span::raw(format!(
                    "   Collection: {}",
                    if collected { "On" } else { "Off" }
                )),
            ]));
            lines.push(Line::from(vec![
                Span::styled(format!("{:<14}  ", "Confidence"), t.dim()),
                Span::styled(value(&r.confidence), t.confidence(&r.confidence)),
            ]));
            if !compact {
                lines.extend([
                    Line::raw(""),
                    Line::raw(value(&r.confidence_reason)),
                    Line::raw(""),
                    fact("Note", &r.reason),
                    Line::raw("Draft decisions. Apply validates and activates them."),
                ]);
            }
        }
    }
    frame.render_widget(
        Paragraph::new(Text::from(lines))
            .style(t.surface())
            .wrap(Wrap { trim: false })
            .scroll((scroll, 0)),
        parts[2],
    );
}
