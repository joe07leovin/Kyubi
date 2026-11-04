//! Read-only operations model and renderer; no native sessions or filesystem access.
use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
};
use selvedge_core::{
    TimestampMs,
    operations::{Freshness, LinkState, Phase, Snapshot, StatusError},
};
use std::{collections::VecDeque, time::Duration};
const WINDOW: i64 = 60;
/// Bounded presentation state; all counters and rates come from StatusRead.
pub struct OperateApp {
    snapshot: Option<Snapshot>,
    error: Option<String>,
    history: VecDeque<(i64, Option<f64>)>,
    source: usize,
    face: usize,
    delivery: bool,
    help: bool,
    details: bool,
    /// Shared semantic palette and terminal capabilities.
    pub theme: Theme,
}
impl OperateApp {
    /// Starts without invented data or a fabricated healthy status.
    pub fn new(theme: Theme) -> Self {
        Self {
            snapshot: None,
            error: None,
            history: VecDeque::new(),
            source: 0,
            face: 0,
            delivery: false,
            help: false,
            details: false,
            theme,
        }
    }
    /// Accept one completed background read; errors retain, but clearly label, the last sample.
    pub fn update(&mut self, result: Result<Snapshot, StatusError>, now: TimestampMs) {
        match result {
            Ok(snapshot) => {
                self.error = None;
                let reset = self
                    .snapshot
                    .as_ref()
                    .is_some_and(|old| old.instance != snapshot.instance || snapshot.at < old.at);
                if !reset && let Some(old) = &self.snapshot {
                    if let Some(selected) = old.sources.get(self.source)
                        && let Some(index) = snapshot
                            .sources
                            .iter()
                            .position(|s| s.device == selected.device)
                    {
                        self.source = index;
                    }
                    if let Some(selected) = old.faces.get(self.face)
                        && let Some(index) =
                            snapshot.faces.iter().position(|f| f.name == selected.name)
                    {
                        self.face = index;
                    }
                }
                if reset {
                    self.history.clear();
                    self.source = 0;
                    self.face = 0;
                }
                let second = snapshot.at.get().div_euclid(1000);
                let changed = self
                    .snapshot
                    .as_ref()
                    .is_none_or(|old| old.at != snapshot.at);
                if changed {
                    let value = (snapshot.phase == Phase::Running
                        && snapshot.freshness(now, Duration::from_secs(5)) == Freshness::Fresh)
                        .then_some(snapshot.values_rate)
                        .flatten()
                        .map(|r| r.per_second)
                        .filter(|n| n.is_finite() && *n >= 0.0);
                    if self.history.back().is_some_and(|(time, _)| *time == second) {
                        self.history.pop_back();
                    }
                    self.history.push_back((second, value));
                    while self.history.len() > WINDOW as usize {
                        self.history.pop_front();
                    }
                    self.history.retain(|(time, _)| *time > second - WINDOW);
                }
                self.source = self.source.min(snapshot.sources.len().saturating_sub(1));
                self.face = self.face.min(snapshot.faces.len().saturating_sub(1));
                self.snapshot = Some(snapshot);
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }
    /// Returns true to quit. This screen cannot edit, approve, apply or write to devices.
    pub fn key(&mut self, key: KeyEvent) -> bool {
        if key.kind == KeyEventKind::Release {
            return false;
        }
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return true;
        }
        match key.code {
            KeyCode::Esc if self.help || self.details => {
                self.help = false;
                self.details = false;
            }
            KeyCode::Char('q') => return true,
            KeyCode::Char('?') => self.help = !self.help,
            KeyCode::Char('i') | KeyCode::Enter => self.details = !self.details,
            KeyCode::Tab => self.delivery = !self.delivery,
            KeyCode::Down | KeyCode::Char('j') => {
                if let Some(s) = &self.snapshot {
                    if self.delivery {
                        self.face = (self.face + 1).min(s.faces.len().saturating_sub(1));
                    } else {
                        self.source = (self.source + 1).min(s.sources.len().saturating_sub(1));
                    }
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.delivery {
                    self.face = self.face.saturating_sub(1);
                } else {
                    self.source = self.source.saturating_sub(1);
                }
            }
            _ => {}
        }
        false
    }
    fn usable(&self, now: TimestampMs) -> bool {
        self.error.is_none()
            && self.snapshot.as_ref().is_some_and(|s| {
                s.phase == Phase::Running
                    && s.freshness(now, Duration::from_secs(5)) == Freshness::Fresh
            })
    }
    fn trend(&self, now: TimestampMs, width: usize) -> String {
        let width = width.min(WINDOW as usize);
        let end = now.get().div_euclid(1000);
        let visible: Vec<_> = (end - width as i64 + 1..=end)
            .map(|at| {
                self.history
                    .iter()
                    .find(|(time, _)| *time == at)
                    .and_then(|(_, value)| *value)
            })
            .collect();
        let max = visible.iter().flatten().copied().fold(0.0, f64::max);
        visible
            .into_iter()
            .map(|point| match point {
                None => {
                    if self.theme.utf8 {
                        '·'
                    } else {
                        ' '
                    }
                }
                Some(n) => {
                    let level = if max > 0.0 {
                        ((n / max) * 7.0).round().clamp(0.0, 7.0) as usize
                    } else {
                        0
                    };
                    if self.theme.utf8 {
                        ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'][level]
                    } else {
                        ['_', '.', '-', '=', '+', '*', '#', '@'][level]
                    }
                }
            })
            .collect()
    }
    /// Render at any terminal size, using timestamped cached evidence only.
    pub fn render(&self, frame: &mut Frame, now: TimestampMs) {
        let t = self.theme;
        let area = frame.area();
        frame.render_widget(Block::default().style(t.surface()), area);
        if area.width < 40 || area.height < 12 {
            frame.render_widget(
                Paragraph::new("Operate needs at least 40 columns / 12 rows. q quits.")
                    .style(t.warning()),
                area,
            );
            return;
        }
        let rows = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(2),
            Constraint::Min(5),
            Constraint::Length(1),
        ])
        .split(area);
        frame.render_widget(
            Paragraph::new(" Selvedge  /  Operate                         Read only")
                .style(t.bar()),
            rows[0],
        );
        let (notice, style) = match (&self.snapshot, &self.error) {
            (None, Some(e)) => (
                format!("Unavailable: {e} | start selvedge run separately"),
                t.warning(),
            ),
            (Some(_), Some(e)) => (
                format!("Unavailable; showing last sample | {e}"),
                t.failure(),
            ),
            (Some(s), None) => {
                let freshness = s.freshness(now, Duration::from_secs(5));
                let phase = match s.phase {
                    Phase::Running => "running",
                    Phase::Stopped => "stopped",
                    Phase::Failed => "failed",
                };
                (
                    format!(
                        "{freshness:?} | last sampled {phase} | updated {} | instance {}",
                        age(Some(s.at), now),
                        s.instance.get()
                    ),
                    if self.usable(now) {
                        t.accent()
                    } else {
                        t.warning()
                    },
                )
            }
            _ => (
                "Waiting for collector status. Start selvedge run in another terminal.".into(),
                t.dim(),
            ),
        };
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled(t.fit(&notice, area.width as usize), style),
                Line::styled(
                    " Session evidence and delivery acknowledgements are separate.",
                    t.dim(),
                ),
            ]),
            rows[1],
        );
        if area.width >= 120 {
            let nav = (area.width / 5).clamp(22, 30);
            let right = (area.width / 3).clamp(36, 48);
            let columns = Layout::horizontal([
                Constraint::Length(nav),
                Constraint::Min(32),
                Constraint::Length(right),
            ])
            .split(rows[2]);
            self.sources(frame, columns[0], now);
            self.activity(frame, columns[1], now);
            self.inspector(frame, columns[2], now);
        } else {
            let panes = Layout::vertical([
                Constraint::Length(11.min(rows[2].height / 2 + 2)),
                Constraint::Min(2),
            ])
            .split(rows[2]);
            self.activity(frame, panes[0], now);
            self.sources(frame, panes[1], now);
        }
        let mut hints = Vec::new();
        for (key, label) in [
            ("q", " quit  "),
            ("?", " help  "),
            (
                "Tab",
                if self.delivery {
                    " sources  "
                } else {
                    " delivery  "
                },
            ),
            ("i", " info  "),
            ("j/k", " select"),
        ] {
            hints.push(Span::styled(key, t.heading()));
            hints.push(Span::raw(label));
        }
        frame.render_widget(Paragraph::new(Line::from(hints)).style(t.bar()), rows[3]);
        if self.help {
            let text = vec![
                "Operate / read only".into(),
                "".into(),
                "Up/Down or j/k   Select source or delivery face".into(),
                "Tab              Switch sources / delivery".into(),
                "Enter or i       Open / close inspector".into(),
                "?                Toggle help".into(),
                "Esc              Close overlay".into(),
                "q or Ctrl+C      Quit; collector keeps running".into(),
                "".into(),
                "Fresh = recently sampled, not a liveness probe.".into(),
                "Gaps in trend = no usable sample; not zero traffic.".into(),
                "Configure separately with: selvedge open".into(),
            ];
            self.overlay(frame, area, " Help ", text, now, false);
        } else if self.details {
            self.overlay(frame, area, " Inspector ", Vec::new(), now, true);
        }
    }
    fn sources(&self, frame: &mut Frame, area: Rect, now: TimestampMs) {
        let t = self.theme;
        let block = panel(
            if self.delivery {
                " Delivery faces "
            } else {
                " Sources "
            },
            t,
            true,
        );
        let inside = block.inner(area);
        frame.render_widget(block, area);
        let Some(snapshot) = &self.snapshot else {
            frame.render_widget(Paragraph::new("No snapshot yet").style(t.dim()), inside);
            return;
        };
        let capacity = inside.height.max(1) as usize;
        let mut lines = Vec::new();
        if self.delivery {
            let start = self.face.saturating_sub(capacity / 2);
            for (i, f) in snapshot.faces.iter().enumerate().skip(start).take(capacity) {
                let label = format!(
                    "{} {:<11} {}",
                    if i == self.face { ">" } else { " " },
                    link(f.link.map(|l| l.state)),
                    f.name
                );
                lines.push(Line::styled(
                    t.fit(&label, inside.width as usize),
                    if i == self.face {
                        t.selection()
                    } else if self.usable(now) {
                        t.link(f.link.map(|l| l.state))
                    } else {
                        t.dim()
                    },
                ));
            }
            if lines.is_empty() {
                lines.push(Line::styled("No observed faces", t.dim()));
            }
        } else {
            let start = self.source.saturating_sub(capacity / 2);
            for (i, s) in snapshot
                .sources
                .iter()
                .enumerate()
                .skip(start)
                .take(capacity)
            {
                let label = format!(
                    "{} {:<11} {}",
                    if i == self.source { ">" } else { " " },
                    link(s.link.map(|l| l.state)),
                    s.device
                );
                lines.push(Line::styled(
                    t.fit(&label, inside.width as usize),
                    if i == self.source {
                        t.selection()
                    } else if self.usable(now) {
                        t.link(s.link.map(|l| l.state))
                    } else {
                        t.dim()
                    },
                ));
            }
            if lines.is_empty() {
                lines.push(Line::styled("No owned sources", t.dim()));
            }
        }
        frame.render_widget(Paragraph::new(lines), inside);
    }
    fn activity(&self, frame: &mut Frame, area: Rect, now: TimestampMs) {
        let t = self.theme;
        let block = panel(" Activity / all sources ", t, false);
        let inside = block.inner(area);
        frame.render_widget(block, area);
        let Some(s) = &self.snapshot else {
            frame.render_widget(
                Paragraph::new("Measurements unavailable").style(t.dim()),
                inside,
            );
            return;
        };
        let rate = s.values_rate.map_or_else(
            || "unavailable".into(),
            |r| {
                format!(
                    "{:.1} values/s ({:.1}s window)",
                    r.per_second,
                    r.window.as_secs_f64()
                )
            },
        );
        let rows = vec![
            format!("Traffic   {rate}"),
            format!(
                "Payload   {} bytes/s",
                s.payload_rate
                    .map_or_else(|| "unavailable".into(), |r| format!("{:.1}", r.per_second))
            ),
            format!(
                "Sealed    {} values / {} gaps",
                s.sealed_values, s.sealed_gaps
            ),
            format!(
                "Raw head  {}",
                s.raw_head
                    .map_or_else(|| "unavailable".into(), |v| v.get().to_string())
            ),
            format!(
                "Append+sync {} / worst {}",
                duration(s.append),
                duration(s.worst_append)
            ),
            format!("Append failures {}", s.append_failures),
        ];
        let mut lines: Vec<_> = rows
            .into_iter()
            .map(|row| Line::raw(t.fit(&row, inside.width as usize)))
            .collect();
        lines.push(Line::styled(
            format!("Trend: last {}s of 60s", inside.width.min(60)),
            t.heading(),
        ));
        lines.push(Line::styled(
            self.trend(now, inside.width as usize),
            if self.usable(now) {
                t.accent()
            } else {
                t.dim()
            },
        ));
        if inside.height > 10 {
            lines.push(Line::raw(""));
            lines.push(Line::styled(
                "DELIVERY / persisted raw-record backlog",
                t.heading(),
            ));
            for (i, f) in s.faces.iter().enumerate() {
                let text = format!(
                    "{} {}: {} records / PUBACK {}",
                    if self.delivery && self.face == i {
                        ">"
                    } else {
                        " "
                    },
                    f.name,
                    f.backlog_records
                        .map_or_else(|| "unavailable".into(), |n| n.to_string()),
                    duration(f.puback)
                );
                lines.push(Line::styled(
                    t.fit(&text, inside.width as usize),
                    if self.delivery && self.face == i {
                        t.selection()
                    } else {
                        t.surface()
                    },
                ));
            }
            if let Some(d) = &s.decision {
                lines.push(Line::raw(""));
                lines.push(Line::styled("RUNTIME SELECTION", t.heading()));
                lines.push(Line::raw(t.fit(
                    &format!("{:?} / {}", d.outcome, d.record),
                    inside.width as usize,
                )));
            }
        }
        frame.render_widget(Paragraph::new(lines), inside);
    }
    fn inspector(&self, frame: &mut Frame, area: Rect, now: TimestampMs) {
        let t = self.theme;
        let block = panel(" Inspector / evidence ", t, false);
        let inside = block.inner(area);
        frame.render_widget(block, area);
        let mut lines = Vec::new();
        if let Some(s) = &self.snapshot {
            if self.delivery {
                if let Some(f) = s.faces.get(self.face) {
                    lines.extend([
                        "DELIVERY".into(),
                        f.name.clone(),
                        format!("Session: {}", link(f.link.map(|l| l.state))),
                        format!("Observed: {}", age(f.link.map(|l| l.at), now)),
                        format!(
                            "Broker: {}",
                            f.broker
                                .as_ref()
                                .map_or_else(|| "unavailable".into(), ToString::to_string)
                        ),
                        "".into(),
                        "ACKNOWLEDGED PREFIX".into(),
                        format!(
                            "Position: {}",
                            f.acknowledged
                                .map_or_else(|| "unavailable".into(), |n| n.get().to_string())
                        ),
                        format!(
                            "Backlog: {} raw records",
                            f.backlog_records
                                .map_or_else(|| "unavailable".into(), |n| n.to_string())
                        ),
                        format!("Last PUBACK: {}", duration(f.puback)),
                        format!("Ack observed: {}", age(f.puback_at, now)),
                    ]);
                    if let Some(d) = &f.diagnostic {
                        lines.push(d.clone());
                    }
                }
            } else if let Some(d) = s.sources.get(self.source) {
                lines.extend([
                    "SOURCE SESSION".into(),
                    d.device.to_string(),
                    format!("Evidence: {}", link(d.link.map(|l| l.state))),
                    format!("Observed: {}", age(d.link.map(|l| l.at), now)),
                    format!(
                        "Worker epoch: {}",
                        d.epoch
                            .map_or_else(|| "unavailable".into(), |e| e.get().to_string())
                    ),
                    "".into(),
                    "SOURCE-DELIVERED".into(),
                    format!("Values: {}", d.received_values),
                    format!("Payload bytes: {}", d.payload_bytes),
                    format!("Last value: {}", age(d.last_received, now)),
                    "".into(),
                    "Idle values can be healthy.".into(),
                ]);
            }
            if let Some(d) = &s.decision {
                lines.extend([
                    "".into(),
                    "RUNTIME AUDIT".into(),
                    format!("{:?}", d.outcome),
                    d.record.to_string(),
                    d.reason.clone(),
                ]);
            }
        } else {
            lines.push("No evidence available".into());
        }
        let lines: Vec<_> = lines
            .into_iter()
            .map(|line: String| {
                let style = if matches!(
                    line.as_str(),
                    "DELIVERY"
                        | "SOURCE SESSION"
                        | "SOURCE-DELIVERED"
                        | "ACKNOWLEDGED PREFIX"
                        | "RUNTIME AUDIT"
                ) {
                    t.heading()
                } else {
                    t.surface()
                };
                Line::styled(t.fit(&line, inside.width as usize), style)
            })
            .collect();
        frame.render_widget(Paragraph::new(lines), inside);
    }
    fn overlay(
        &self,
        frame: &mut Frame,
        area: Rect,
        title: &str,
        lines: Vec<String>,
        now: TimestampMs,
        inspect: bool,
    ) {
        let width = area.width.saturating_sub(4).min(76);
        let height = area.height.saturating_sub(4).min(27);
        let rect = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 2,
            width,
            height,
        );
        frame.render_widget(Clear, rect);
        if inspect {
            self.inspector(frame, rect, now);
        } else {
            frame.render_widget(
                Paragraph::new(
                    lines
                        .into_iter()
                        .map(|s| Line::raw(self.theme.fit(&s, width.saturating_sub(2) as usize)))
                        .collect::<Vec<_>>(),
                )
                .block(panel(title, self.theme, true)),
                rect,
            );
        }
    }
}
fn panel(title: &str, t: Theme, focused: bool) -> Block<'_> {
    Block::default()
        .title(title)
        .style(t.surface())
        .borders(Borders::ALL)
        .border_set(t.borders())
        .border_style(if focused { t.accent() } else { t.dim() })
        .title_style(t.heading())
}
fn link(state: Option<LinkState>) -> &'static str {
    match state {
        Some(LinkState::Up) => "Up",
        Some(LinkState::Connecting) => "Connecting",
        Some(LinkState::Down) => "Down",
        Some(LinkState::Closed) => "Closed",
        Some(LinkState::Failed) => "Failed",
        None => "Unavailable",
    }
}
fn duration(d: Option<Duration>) -> String {
    d.map_or_else(
        || "unavailable".into(),
        |d| format!("{:.2} ms", d.as_secs_f64() * 1000.0),
    )
}
fn age(at: Option<TimestampMs>, now: TimestampMs) -> String {
    at.map_or_else(
        || "unavailable".into(),
        |at| match now.get().checked_sub(at.get()) {
            Some(n) if n >= 0 => format!("{:.1}s ago", n as f64 / 1000.0),
            _ => "clock skew".into(),
        },
    )
}

#[cfg(test)]
#[path = "../tests/support/operate_fixture.rs"]
mod fixture;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trends_are_bounded_reset_on_restart_and_leave_missing_samples_as_gaps() {
        let mut app = OperateApp::new(Theme::new(false, true));
        for n in 0..1000 {
            let mut s = fixture::snapshot();
            s.at = TimestampMs::new(n * 1000);
            app.update(Ok(s), TimestampMs::new(n * 1000));
        }
        assert_eq!(app.history.len(), 60);
        let mut s = fixture::snapshot();
        s.instance = selvedge_core::SeqId::new(100).unwrap();
        s.at = TimestampMs::new(1_000_000);
        s.values_rate = None;
        app.update(Ok(s.clone()), s.at);
        assert_eq!(app.history.len(), 1);
        assert!(app.trend(s.at, 60).chars().all(|c| c == '·'));
        s.at = TimestampMs::new(1_004_000);
        s.values_rate = Some(selvedge_core::operations::Rate {
            per_second: 0.0,
            window: Duration::from_secs(1),
        });
        app.update(Ok(s.clone()), s.at);
        assert!(app.trend(s.at, 5).ends_with("···▁"));
        app.update(Ok(s.clone()), s.at);
        assert_eq!(
            app.history.len(),
            2,
            "unchanged cache cannot create samples"
        );
        s.at = TimestampMs::new(900_000);
        app.update(Ok(s.clone()), s.at);
        assert_eq!(
            app.history.len(),
            1,
            "clock rollback clears mixed timelines"
        );
    }
    #[test]
    fn selection_follows_identity_when_sources_are_inserted() {
        let mut app = OperateApp::new(Theme::new(false, true));
        let mut s = fixture::snapshot();
        app.update(Ok(s.clone()), s.at);
        app.key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        let selected = s.sources[1].device.clone();
        let mut extra = s.sources[0].clone();
        extra.device = selvedge_core::DeviceId::new("added").unwrap();
        s.sources.insert(0, extra);
        app.update(Ok(s.clone()), s.at);
        assert_eq!(s.sources[app.source].device, selected);
    }
}
