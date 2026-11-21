//! Read-only operations model and renderer; no native sessions or filesystem access.
use crate::theme::Theme;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use kyubi_adapter_contract::operations::{Freshness, LinkState, Phase, Snapshot, StatusError};
use kyubi_core::TimestampMs;
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Clear, Paragraph},
};
use std::{collections::VecDeque, time::Duration};
const INGRESS: usize = 0;
const EGRESS: usize = 1;
const WRITES: usize = 2;
type Rates = [Option<f64>; 3];

#[cfg(test)]
fn observed_rates(old: Option<&Snapshot>, new: &Snapshot) -> Rates {
    observed_rates_with_policy(old, new, crate::theme::default_ui_policy())
}
fn observed_rates_with_policy(
    old: Option<&Snapshot>,
    new: &Snapshot,
    policy: kyubi_adapter_contract::configuration::UiPolicy,
) -> Rates {
    let ingress = new
        .values_rate
        .map(|r| r.per_second)
        .filter(|n| n.is_finite() && *n >= 0.0);
    let Some(old) = old.filter(|s| s.instance == new.instance && s.phase == Phase::Running) else {
        return [ingress, None, None];
    };
    let Some(ms) = new
        .at
        .get()
        .checked_sub(old.at.get())
        .filter(|&ms| ms > 0 && ms as u64 <= policy.freshness_ms.get())
    else {
        return [ingress, None, None];
    };
    let per_second = |delta: u64| delta as f64 * 1000.0 / ms as f64;
    let writes = new
        .raw_head
        .zip(old.raw_head)
        .and_then(|(new, old)| new.get().checked_sub(old.get()))
        .map(per_second);
    let egress = (!new.faces.is_empty() && new.faces.len() == old.faces.len())
        .then(|| {
            new.faces
                .iter()
                .zip(&old.faces)
                .try_fold(0_u64, |sum, (new, old)| {
                    if new.name != old.name {
                        return None;
                    }
                    let delta = new
                        .acknowledged?
                        .get()
                        .checked_sub(old.acknowledged?.get())?;
                    sum.checked_add(delta)
                })
        })
        .flatten()
        .map(per_second);
    [ingress, egress, writes]
}

/// Bounded presentation state; all counters and rates come from StatusRead.
pub struct OperateApp {
    policy: kyubi_adapter_contract::configuration::UiPolicy,
    colors: crate::theme::ActivityColors,
    snapshot: Option<Snapshot>,
    error: Option<String>,
    history: VecDeque<(i64, Rates)>,
    source: usize,
    face: usize,
    delivery: bool,
    help: bool,
    details: bool,
    /// Shared semantic palette and terminal capabilities.
    pub theme: Theme,
}
impl OperateApp {
    pub(crate) fn with_policy(
        mut self,
        policy: kyubi_adapter_contract::configuration::UiPolicy,
    ) -> Self {
        self.policy = policy;
        self
    }
    /// Starts without invented data or a fabricated healthy status.
    pub fn new(theme: Theme) -> Self {
        Self::with_colors(theme, crate::theme::Settings::default().colors)
    }

    pub(crate) fn with_colors(theme: Theme, colors: crate::theme::ActivityColors) -> Self {
        Self {
            policy: crate::theme::default_ui_policy(),
            colors,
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
                    let value = if snapshot.phase == Phase::Running
                        && snapshot
                            .freshness(now, Duration::from_millis(self.policy.freshness_ms.get()))
                            == Freshness::Fresh
                    {
                        observed_rates_with_policy(self.snapshot.as_ref(), &snapshot, self.policy)
                    } else {
                        [None; 3]
                    };
                    if self.history.back().is_some_and(|(time, _)| *time == second) {
                        self.history.pop_back();
                    }
                    self.history.push_back((second, value));
                    while self.history.len() > self.policy.history_seconds.get() as usize {
                        self.history.pop_front();
                    }
                    self.history.retain(|(time, _)| {
                        *time > second - i64::from(self.policy.history_seconds.get())
                    });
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
                    && s.freshness(now, Duration::from_millis(self.policy.freshness_ms.get()))
                        == Freshness::Fresh
            })
    }
    /// App-bar observation, explicitly sampled rather than a process liveness claim.
    pub(crate) fn status_chip(&self, now: TimestampMs, compact: bool) -> (String, Style) {
        if self.error.is_some() {
            return (
                (if compact {
                    "Unavailable"
                } else {
                    "Collector unavailable"
                })
                .into(),
                self.theme.warning(),
            );
        }
        let Some(sample) = &self.snapshot else {
            return (
                (if compact {
                    "Waiting"
                } else {
                    "Collector: waiting"
                })
                .into(),
                self.theme.dim(),
            );
        };
        let freshness =
            sample.freshness(now, Duration::from_millis(self.policy.freshness_ms.get()));
        let phase = match sample.phase {
            Phase::Running => "running",
            Phase::Stopped => "stopped",
            Phase::Failed => "failed",
        };
        let label = if compact {
            match freshness {
                Freshness::Stale => "Stale sample".into(),
                Freshness::ClockSkew => "Clock skew".into(),
                Freshness::Fresh => match sample.phase {
                    Phase::Running => "Sample fresh".into(),
                    Phase::Stopped => "Stopped sample".into(),
                    Phase::Failed => "Failed sample".into(),
                },
            }
        } else {
            format!(
                "Sampled {phase} {} {freshness:?}",
                if self.theme.utf8 { "·" } else { "|" }
            )
        };
        (
            label,
            if self.usable(now) {
                self.theme.success()
            } else {
                self.theme.warning()
            },
        )
    }
    fn trend(&self, now: TimestampMs, width: usize, stream: usize) -> (String, f64, usize) {
        let width = width.min(self.policy.history_seconds.get() as usize);
        let end = now.get().div_euclid(1000);
        let visible: Vec<_> = (end - width as i64 + 1..=end)
            .map(|at| {
                self.history
                    .iter()
                    .find(|(time, _)| *time == at)
                    .and_then(|(_, value)| value[stream])
            })
            .collect();
        let max = visible.iter().flatten().copied().fold(0.0, f64::max);
        let samples = visible.iter().flatten().count();
        let graph = visible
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
            .collect();
        (graph, max, samples)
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
            Paragraph::new(" Kyubi  /  Operate                         Read only").style(t.bar()),
            rows[0],
        );
        let (notice, style) = match (&self.snapshot, &self.error) {
            (None, Some(e)) => (
                format!("Unavailable: {e} | start kyubi run separately"),
                t.warning(),
            ),
            (Some(_), Some(e)) => (
                format!("Unavailable; showing last sample | {e}"),
                t.failure(),
            ),
            (Some(s), None) => {
                let freshness =
                    s.freshness(now, Duration::from_millis(self.policy.freshness_ms.get()));
                let phase = match s.phase {
                    Phase::Running => "running",
                    Phase::Stopped => "stopped",
                    Phase::Failed => "failed",
                };
                (
                    format!(
                        "Collector {phase} | {freshness:?} | sampled {}",
                        age(Some(s.at), now)
                    ),
                    if self.usable(now) {
                        t.accent()
                    } else {
                        t.warning()
                    },
                )
            }
            _ => (
                "Waiting for collector status. Start kyubi run in another terminal.".into(),
                t.dim(),
            ),
        };
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled(t.fit(&notice, area.width as usize), style),
                Line::styled(
                    " Trends: oldest left, newest right | Tab switches sources/publishers",
                    t.dim(),
                ),
            ]),
            rows[1],
        );
        let card_height = if area.width >= 112 { 6 } else { 10 };
        let activity_height = rows[2].height.saturating_sub(3).min(card_height);
        let dashboard = Layout::vertical([
            Constraint::Length(activity_height),
            Constraint::Length(4),
            Constraint::Min(2),
        ])
        .split(rows[2]);
        self.activity(frame, dashboard[0], now);
        self.storage(frame, dashboard[1], now);
        if area.width >= 120 {
            let columns = Layout::horizontal([
                Constraint::Percentage(27),
                Constraint::Percentage(30),
                Constraint::Percentage(43),
            ])
            .split(dashboard[2]);
            self.connections(frame, columns[0], now, false);
            self.connections(frame, columns[1], now, true);
            self.inspector(frame, columns[2], now);
        } else if area.width >= 72 {
            let columns =
                Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)])
                    .split(dashboard[2]);
            self.connections(frame, columns[0], now, self.delivery);
            self.inspector(frame, columns[1], now);
        } else {
            self.connections(frame, dashboard[2], now, self.delivery);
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
        frame.render_widget(
            Paragraph::new(Line::from(hints))
                .style(t.dim())
                .alignment(ratatui::layout::Alignment::Right),
            rows[3],
        );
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
                "Configure separately with: kyubi open".into(),
            ];
            self.overlay(frame, area, " Help ", text, now, false);
        } else if self.details {
            self.overlay(frame, area, " Inspector ", Vec::new(), now, true);
        }
    }
    fn storage(&self, frame: &mut Frame, area: Rect, now: TimestampMs) {
        let panes = Layout::horizontal([Constraint::Ratio(1, 2); 2])
            .spacing(1)
            .split(area);
        let sample = self.snapshot.as_ref().and_then(|s| s.storage.as_ref());
        let fresh = self.usable(now)
            && sample.is_some_and(|s| {
                now.get()
                    .checked_sub(s.at_ms)
                    .is_some_and(|age| age >= 0 && age as u64 <= self.policy.freshness_ms.get())
            });
        for (index, title) in [
            "Disk usage · configured WAL volume",
            "WAL share of volume · logical segments",
        ]
        .into_iter()
        .enumerate()
        {
            let t = self.theme.with_accent(if index == 0 {
                self.colors.reads
            } else {
                self.colors.writes
            });
            let title = if t.utf8 {
                title.into()
            } else {
                title.replace('·', "|")
            };
            let block = panel(&title, t, false);
            let inside = block.inner(panes[index]);
            frame.render_widget(block, panes[index]);
            let values = sample.filter(|_| fresh).and_then(|s| {
                let total = s.total_bytes.filter(|n| *n > 0)?;
                let used = if index == 0 {
                    total.checked_sub(s.free_bytes?)?
                } else {
                    s.wal_segment_bytes?
                };
                (used <= total).then_some((used, total))
            });
            let lines = if let Some((used, total)) = values {
                let width = usize::from(inside.width);
                let bar_width = width.saturating_sub(" 100.0%".len());
                let filled = ((u128::from(used) * bar_width as u128) / u128::from(total)) as usize;
                let bar = format!(
                    "{}{} {:.1}%",
                    (if t.utf8 { "█" } else { "#" }).repeat(filled),
                    (if t.utf8 { "░" } else { "-" }).repeat(bar_width.saturating_sub(filled)),
                    used as f64 * 100.0 / total as f64
                );
                let mut lines = vec![
                    Line::styled(bar, t.heading()),
                    Line::from(format!("{used} / {total} bytes")),
                ];
                if index == 0 {
                    lines.push(Line::styled(
                        format!(
                            "Caller available: {} bytes",
                            sample
                                .and_then(|s| s.available_bytes)
                                .map_or_else(|| "Unavailable".into(), |v| v.to_string())
                        ),
                        t.dim(),
                    ));
                }
                lines
            } else {
                vec![
                    Line::styled(
                        if fresh {
                            "Unavailable"
                        } else {
                            if t.utf8 {
                                "Unavailable · no fresh measurement"
                            } else {
                                "Unavailable | no fresh measurement"
                            }
                        },
                        t.dim(),
                    ),
                    Line::styled(
                        sample
                            .and_then(|s| s.unavailable.as_deref())
                            .unwrap_or("Measured storage evidence is required"),
                        t.dim(),
                    ),
                ]
            };
            frame.render_widget(Paragraph::new(lines), inside);
        }
    }
    fn connections(&self, frame: &mut Frame, area: Rect, now: TimestampMs, delivery: bool) {
        let t = self.theme.with_accent(if delivery {
            self.colors.egress
        } else {
            self.colors.ingress
        });
        let focused = self.delivery == delivery && !self.details && !self.help;
        let block = panel(
            if delivery {
                " Kyubi Host / publishers "
            } else {
                " Sources "
            },
            t,
            focused,
        );
        let inside = block.inner(area);
        frame.render_widget(block, area);
        let Some(snapshot) = &self.snapshot else {
            frame.render_widget(Paragraph::new("No snapshot yet").style(t.dim()), inside);
            return;
        };
        let capacity = inside.height.max(1) as usize;
        let mut lines = Vec::new();
        if delivery {
            let start = self.face.saturating_sub(capacity / 2);
            for (i, f) in snapshot.faces.iter().enumerate().skip(start).take(capacity) {
                let label = format!(
                    "{} {:<11} {}",
                    if focused && i == self.face { ">" } else { " " },
                    t.link_label(f.link.map(|l| l.state), self.usable(now)),
                    f.name
                );
                lines.push(Line::styled(
                    t.row(&label, inside.width as usize),
                    if focused && i == self.face {
                        t.selection()
                    } else if self.usable(now) {
                        t.link(f.link.map(|l| l.state))
                    } else {
                        t.dim()
                    },
                ));
            }
            if lines.is_empty() {
                lines.push(Line::styled(
                    "No publishers observed. F1 Shift+P opens settings.",
                    t.dim(),
                ));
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
                    if focused && i == self.source {
                        ">"
                    } else {
                        " "
                    },
                    t.link_label(s.link.map(|l| l.state), self.usable(now)),
                    s.device
                );
                lines.push(Line::styled(
                    t.row(&label, inside.width as usize),
                    if focused && i == self.source {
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
        let cards = [
            (
                "Ingress",
                "Sealed readings/s",
                Some(INGRESS),
                crate::theme::rgb(self.colors.ingress),
            ),
            (
                "Egress",
                "ACK cursor records/s",
                Some(EGRESS),
                crate::theme::rgb(self.colors.egress),
            ),
            (
                "WAL writes",
                "Sealed raw records/s",
                Some(WRITES),
                crate::theme::rgb(self.colors.writes),
            ),
            (
                "Reads",
                "Read requests/s",
                None,
                crate::theme::rgb(self.colors.reads),
            ),
        ];
        let wide = area.width >= 112;
        let rows = if wide {
            vec![area]
        } else {
            Layout::vertical([Constraint::Percentage(50); 2])
                .split(area)
                .to_vec()
        };
        let columns = if wide { 4 } else { 2 };
        for (row, cards) in rows.into_iter().zip(cards.chunks(columns)) {
            let panes = Layout::horizontal(vec![Constraint::Ratio(1, columns as u32); columns])
                .spacing(1)
                .split(row);
            for (&(title, unit, stream, color), &pane) in cards.iter().zip(panes.iter()) {
                let accent = if t.no_color {
                    Style::default()
                } else {
                    Style::default().fg(color)
                };
                let block = panel(title, t, false)
                    .title_style(accent.add_modifier(Modifier::BOLD))
                    .border_style(accent.add_modifier(Modifier::DIM));
                let inside = block.inner(pane);
                let width = usize::from(inside.width);
                let mut lines = vec![Line::styled(t.fit(unit, width), t.dim())];
                if let Some(stream) = stream {
                    let chart_width = width.min(self.policy.history_seconds.get() as usize);
                    let (graph, peak, samples) = self.trend(now, chart_width, stream);
                    if self.usable(now) && samples >= 2 {
                        lines.push(Line::styled(graph, accent));
                        lines.push(Line::styled(
                            t.fit(&format!("{chart_width}s | peak {peak:.1}/s"), width),
                            accent.add_modifier(Modifier::BOLD),
                        ));
                    } else {
                        lines.push(Line::styled(
                            if self.usable(now) {
                                "Waiting for samples"
                            } else {
                                "No fresh measurements"
                            },
                            t.dim(),
                        ));
                    }
                } else {
                    lines.push(Line::styled("Not measured", t.dim()));
                }
                frame.render_widget(Paragraph::new(lines).block(block), pane);
            }
        }
    }
    fn inspector(&self, frame: &mut Frame, area: Rect, now: TimestampMs) {
        let t = self.theme.with_accent(if self.delivery {
            self.colors.egress
        } else {
            self.colors.ingress
        });
        let block = panel(" Selected connection ", t, false);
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
                    if self.usable(now)
                        && let Some(backlog) = f.backlog_records
                    {
                        if let Some(maximum) = s
                            .faces
                            .iter()
                            .filter_map(|face| face.backlog_records)
                            .max()
                            .filter(|n| *n > 0)
                        {
                            let width = usize::from(inside.width);
                            let filled = ((u128::from(backlog) * width as u128)
                                / u128::from(maximum))
                                as usize;
                            lines.push(format!(
                                "{}{}",
                                (if t.utf8 { "█" } else { "#" }).repeat(filled),
                                (if t.utf8 { "░" } else { "-" })
                                    .repeat(width.saturating_sub(filled))
                            ));
                            lines.push(format!(
                                "Scale: largest publisher backlog ({maximum} records)"
                            ));
                        } else {
                            lines.push("No queued raw records at this sample".into());
                        }
                    }
                    if let Some(d) = &f.diagnostic {
                        lines.push(d.clone());
                    }
                }
            } else if let Some(d) = s.sources.get(self.source) {
                if let Some(cause) = &d.diagnostic {
                    lines.push(cause.clone());
                    lines.push(d.next_try.map_or_else(
                        || "Stopped; no retry scheduled".into(),
                        |at| format!("Next try: {}", at.get()),
                    ));
                }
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
            lines.extend([
                String::new(),
                "WAL".into(),
                format!(
                    "{} readings | {} gaps | {} append failures",
                    s.sealed_values, s.sealed_gaps, s.append_failures
                ),
                format!(
                    "Append and sync: {} | worst {}",
                    duration(s.append),
                    duration(s.worst_append)
                ),
            ]);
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
                        | "WAL"
                        | "RUNTIME AUDIT"
                ) {
                    t.heading()
                } else {
                    t.surface()
                };
                if style == t.heading() {
                    Line::styled(t.fit(&line, inside.width as usize), style)
                } else {
                    crate::presentation::detail(&t.fit(&line, inside.width as usize), t)
                }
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
    crate::presentation::panel(title, t, focused)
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
    fn injected_policy_controls_freshness_and_the_graph_window() {
        let mut policy = crate::theme::default_ui_policy();
        policy.freshness_ms = std::num::NonZeroU64::new(700).unwrap();
        policy.history_seconds = std::num::NonZeroU32::new(3).unwrap();
        let mut app = OperateApp::new(Theme::new(false, true)).with_policy(policy);
        for n in 0..10 {
            let mut snapshot = fixture::snapshot();
            snapshot.at = TimestampMs::new(n * 1000);
            app.update(Ok(snapshot), TimestampMs::new(n * 1000));
        }
        assert_eq!(app.history.len(), 3);
        let old = fixture::snapshot();
        let mut new = old.clone();
        new.at = TimestampMs::new(old.at.get() + 800);
        assert!(observed_rates_with_policy(Some(&old), &new, policy)[WRITES].is_none());
        assert_eq!(
            new.freshness(
                TimestampMs::new(new.at.get() + 701),
                Duration::from_millis(app.policy.freshness_ms.get())
            ),
            Freshness::Stale
        );
    }

    #[test]
    fn cursor_rates_require_comparable_snapshots() {
        use kyubi_core::SeqId;
        let mut old = fixture::snapshot();
        old.faces.truncate(1);
        old.faces[0].acknowledged = SeqId::new(10).ok();
        old.raw_head = SeqId::new(20).ok();
        let mut new = old.clone();
        new.at = TimestampMs::new(old.at.get() + 2000);
        new.faces[0].acknowledged = SeqId::new(14).ok();
        new.raw_head = SeqId::new(30).ok();
        assert_eq!(observed_rates(Some(&old), &new)[EGRESS], Some(2.0));
        assert_eq!(observed_rates(Some(&old), &new)[WRITES], Some(5.0));
        new.faces[0].acknowledged = SeqId::new(9).ok();
        assert_eq!(observed_rates(Some(&old), &new)[EGRESS], None);
        new.instance = SeqId::new(old.instance.get() + 1).unwrap();
        assert_eq!(observed_rates(Some(&old), &new)[WRITES], None);
    }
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
        s.instance = kyubi_core::SeqId::new(100).unwrap();
        s.at = TimestampMs::new(1_000_000);
        s.values_rate = None;
        app.update(Ok(s.clone()), s.at);
        assert_eq!(app.history.len(), 1);
        assert!(app.trend(s.at, 60, INGRESS).0.chars().all(|c| c == '·'));
        s.at = TimestampMs::new(1_004_000);
        s.values_rate = Some(kyubi_adapter_contract::operations::Rate {
            per_second: 0.0,
            window: Duration::from_secs(1),
        });
        app.update(Ok(s.clone()), s.at);
        assert!(app.trend(s.at, 5, INGRESS).0.ends_with("···▁"));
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
        extra.device = kyubi_core::DeviceId::new("added").unwrap();
        s.sources.insert(0, extra);
        app.update(Ok(s.clone()), s.at);
        assert_eq!(s.sources[app.source].device, selected);
    }
}
