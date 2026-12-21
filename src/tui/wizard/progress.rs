//! The progress screen shown after Burn was confirmed in the wizard: what
//! stage the write is in, how far along it is, and how it ended.

use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    symbols,
    text::{Line, Span},
    widgets::{Axis, Chart, Dataset, GraphType, Paragraph, Wrap},
};

use super::{
    chrome::{
        bar_spans, ellipsize_end, format_duration, format_size, render_popup, split_rows,
        text_width,
    },
    sidebar::BurnButton,
    theme,
};
use crate::{facade::WVState, util::byteseries::ByteSeries};

/// Width from which the four figures fit on one row, and the width of each
/// of the three short ones there.
const FIGURES_ROW_WIDTH: u16 = 60;
const FIGURE_WIDTH: u16 = 13;

/// Smallest height the speed graph is worth drawing in.
const MIN_GRAPH_HEIGHT: u16 = 5;

/// The stages of a burn, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// Checking the image against its hash; done before the write starts.
    Check,
    /// Writing the image to the drive.
    Write,
    /// Reading the drive back and comparing.
    Verify,
    /// Finished, successfully or not.
    Done,
}

impl Stage {
    const ALL: [Stage; 4] = [Stage::Check, Stage::Write, Stage::Verify, Stage::Done];

    fn label(self) -> &'static str {
        match self {
            Stage::Check => "Check image",
            Stage::Write => "Write",
            Stage::Verify => "Verify",
            Stage::Done => "Done",
        }
    }
}

/// What the user decided on the progress screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressOutcome {
    /// Keep showing progress.
    Stay,
    /// Leave the program.
    Quit,
}

/// Facts about the burn that the write state itself does not carry.
#[derive(Debug, Clone, Copy)]
pub struct ProgressInfo<'a> {
    /// Whether the image was checked against a hash before writing.
    pub hash_verified: bool,
    /// Where the log file is, for error reports.
    pub log_path: &'a str,
}

/// State of the progress screen.
#[derive(Debug, Default)]
pub struct ProgressScreen {
    /// Whether the "stop writing?" pop-up is open.
    quit_modal: bool,
    /// The highest speed seen so far, so the graph's scale only ever grows.
    max_speed: f64,
}

/// Which stage the write is in and how much of that stage is done, from 0
/// to 1.
pub fn stage_and_ratio(child: &WVState) -> (Stage, f64) {
    let clamp = |r: f64| {
        if r.is_finite() {
            r.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    match child {
        WVState::Writing(st) => (Stage::Write, clamp(st.approximate_ratio())),
        WVState::Verifying {
            verify_hist,
            total_write_bytes,
            ..
        } => (
            Stage::Verify,
            clamp(verify_hist.bytes_encountered() as f64 / *total_write_bytes as f64),
        ),
        WVState::Finished { .. } => (Stage::Done, 1.0),
    }
}

/// How the Burn button looks while the write runs and after it.
pub fn burn_button(child: &WVState) -> BurnButton {
    let (stage, ratio) = stage_and_ratio(child);
    let percent = (ratio * 100.0).floor() as u64;
    match (stage, child) {
        (Stage::Write | Stage::Check, _) => BurnButton::Burning(format!("Burning… {percent}%")),
        (Stage::Verify, _) => BurnButton::Burning(format!("Verifying… {percent}%")),
        (Stage::Done, WVState::Finished { result: Err(_), .. }) => BurnButton::Failed,
        (Stage::Done, _) => BurnButton::Done,
    }
}

/// Average speed of a series in bytes per second, or 0 before there is any
/// data.
fn average_speed(series: &ByteSeries) -> f64 {
    series.total_avg_speed().0
}

impl ProgressScreen {
    /// React to a key press. `finished` says whether the write has ended.
    ///
    /// While the write runs, quitting takes two steps, like in the `burn`
    /// progress view: `q` asks, `q` again quits.
    pub fn handle_key(&mut self, key: KeyEvent, finished: bool) -> ProgressOutcome {
        let ctrl_c =
            key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c');
        if self.quit_modal {
            match key.code {
                KeyCode::Char('q') | KeyCode::Char('Q') => return ProgressOutcome::Quit,
                _ if ctrl_c => return ProgressOutcome::Quit,
                KeyCode::Esc => self.quit_modal = false,
                _ => (),
            }
            return ProgressOutcome::Stay;
        }
        let wants_out = ctrl_c
            || matches!(
                key.code,
                KeyCode::Char('q') | KeyCode::Char('Q') | KeyCode::Esc
            );
        if !wants_out {
            return ProgressOutcome::Stay;
        }
        if finished {
            ProgressOutcome::Quit
        } else {
            self.quit_modal = true;
            ProgressOutcome::Stay
        }
    }

    /// Whether the "stop writing?" pop-up is open.
    #[cfg(test)]
    pub fn quit_modal_is_open(&self) -> bool {
        self.quit_modal
    }

    /// Title of the panel and the note next to it.
    pub fn title_and_note(child: &WVState) -> (&'static str, &'static str) {
        match child {
            WVState::Writing(_) => ("Writing", "do not remove the drive"),
            WVState::Verifying { .. } => ("Verifying", "do not remove the drive"),
            WVState::Finished { result: Ok(()), .. } => ("Done", "you can remove the drive"),
            WVState::Finished { result: Err(_), .. } => ("Failed", "the drive is not usable as is"),
        }
    }

    /// Key bindings, for the bottom bar.
    pub fn key_hints(&self, finished: bool) -> Vec<(&'static str, &'static str)> {
        match (self.quit_modal, finished) {
            (true, _) => vec![("q", "stop and quit"), ("Esc", "keep going")],
            (false, true) => vec![("q", "quit")],
            (false, false) => vec![("q", "stop")],
        }
    }

    /// Draw the progress into the content area of its panel. `now` is the
    /// current time, passed in so that tests are deterministic.
    pub fn render(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        child: &WVState,
        now: Instant,
        info: ProgressInfo,
    ) {
        let (stage, ratio) = stage_and_ratio(child);
        let failed = matches!(child, WVState::Finished { result: Err(_), .. });

        let [_, rest] = split_rows(area, 1);
        let [stages_area, rest] = split_rows(rest, 1);
        let [_, rest] = split_rows(rest, 1);
        let [bar_area, rest] = split_rows(rest, 1);
        let [_, rest] = split_rows(rest, 1);
        // Four figures side by side if they fit, otherwise two by two.
        let figures_height = if rest.width >= FIGURES_ROW_WIDTH {
            2
        } else {
            5
        };
        let [figures_area, rest] = split_rows(rest, figures_height);
        let [_, rest] = split_rows(rest, 1);

        frame.render_widget(
            Paragraph::new(stage_line(stage, failed, info.hash_verified)),
            stages_area,
        );

        // The big bar, with the percentage at its right end.
        let percent = format!(" {:>3}%", (ratio * 100.0).floor() as u64);
        let bar_width = (bar_area.width as usize).saturating_sub(text_width(&percent));
        let bar_style = if failed {
            theme::danger()
        } else if stage == Stage::Done {
            theme::success()
        } else {
            theme::accent()
        };
        let mut spans = bar_spans(ratio, bar_width, bar_style);
        spans.push(Span::styled(percent, theme::bold()));
        frame.render_widget(Paragraph::new(Line::from(spans)), bar_area);

        render_figures(frame, figures_area, child, now);

        match child {
            WVState::Finished {
                result: Err(error), ..
            } => {
                frame.render_widget(
                    Paragraph::new(vec![
                        Line::styled("! Writing failed", theme::danger()),
                        Line::raw(error.to_string()),
                        Line::default(),
                        Line::styled(format!("Log file: {}", info.log_path), theme::dim()),
                    ])
                    .wrap(Wrap { trim: false }),
                    rest,
                );
            }
            _ => {
                let [message_area, graph_area] = if stage == Stage::Done {
                    split_rows(rest, 2)
                } else {
                    split_rows(rest, 0)
                };
                if stage == Stage::Done {
                    frame.render_widget(
                        Paragraph::new(Line::styled(
                            "✓ The image was written and read back correctly.",
                            theme::success(),
                        )),
                        message_area,
                    );
                }
                self.render_graph(frame, graph_area, child, now);
            }
        }
    }

    /// Draw the write and verify speeds over time.
    fn render_graph(&mut self, frame: &mut Frame, area: Rect, child: &WVState, now: Instant) {
        if area.height < MIN_GRAPH_HEIGHT || area.width < 20 {
            return;
        }
        let [label_area, chart_area] = split_rows(area, 1);
        // The chart's own legend box would cover the line, so the legend
        // goes on the caption instead.
        let mut caption = vec![
            Span::styled("Speed over time   ", theme::dim()),
            Span::styled("━", theme::accent()),
            Span::styled(" write", theme::dim()),
        ];
        if child.verify_hist().is_some() {
            caption.extend([
                Span::styled("   ━", theme::bar()),
                Span::styled(" verify", theme::dim()),
            ]);
        }

        let write = child.write_hist();
        let end = match child {
            WVState::Finished { finish_time, .. } => *finish_time,
            _ => now,
        };
        let max_time = f64::max(end.duration_since(write.start()).as_secs_f64(), 3.0);
        let window = max_time / chart_area.width as f64;

        let write_speeds: Vec<(f64, f64)> = write.speeds(window).collect();
        let verify_speeds: Vec<(f64, f64)> = child
            .verify_hist()
            .map(|verify| {
                verify
                    .speeds(window)
                    .map(|(x, y)| (x + write.last_datapoint().0, y))
                    .collect()
            })
            .unwrap_or_default();
        self.max_speed = write_speeds
            .iter()
            .chain(&verify_speeds)
            .map(|&(_, y)| y)
            .filter(|y| y.is_finite())
            .fold(self.max_speed, f64::max);
        // A write that was over before a single sample came in has nothing to
        // plot.
        if self.max_speed <= 0.0 {
            return;
        }
        let top = self.max_speed;
        frame.render_widget(Paragraph::new(Line::from(caption)), label_area);

        let dataset = |name: &'static str, data, style| {
            Dataset::default()
                .name(name)
                .marker(symbols::Marker::Braille)
                .graph_type(GraphType::Line)
                .style(style)
                .data(data)
        };
        let mut datasets = vec![dataset("write", &write_speeds, theme::accent())];
        if !verify_speeds.is_empty() {
            datasets.push(dataset("verify", &verify_speeds, theme::bar()));
        }

        let label = |text: String| Span::styled(text, theme::dim());
        let chart = Chart::new(datasets)
            .legend_position(None)
            .x_axis(
                Axis::default()
                    .style(theme::dim())
                    .bounds([0.0, max_time])
                    .labels([label("0:00".into()), label(format_duration(max_time))]),
            )
            .y_axis(
                Axis::default()
                    .style(theme::dim())
                    .bounds([0.0, top])
                    .labels([
                        label("0".into()),
                        label(format!("{}/s", format_size(top as u64))),
                    ]),
            );
        frame.render_widget(chart, chart_area);
    }

    /// Draw the "stop writing?" pop-up over the dimmed screen.
    pub fn render_quit_modal(&self, frame: &mut Frame) {
        if !self.quit_modal {
            return;
        }
        let width = frame.area().width.saturating_sub(4).min(56);
        let inner = render_popup(
            frame,
            width,
            6,
            "Stop writing?",
            theme::danger(),
            theme::danger(),
        );
        frame.render_widget(
            Paragraph::new(vec![
                Line::default(),
                Line::raw("The drive will be left half written and unusable."),
                Line::default(),
                Line::from(vec![
                    Span::styled("q", theme::key()),
                    Span::styled(" stop and quit    ", theme::dim()),
                    Span::styled("Esc", theme::key()),
                    Span::styled(" keep going", theme::dim()),
                ]),
            ])
            .wrap(Wrap { trim: false }),
            inner,
        );
    }
}

/// The line of stages: finished ones checked, the current one marked.
fn stage_line(current: Stage, failed: bool, hash_verified: bool) -> Line<'static> {
    let mut spans = Vec::new();
    for stage in Stage::ALL {
        if !spans.is_empty() {
            spans.push(Span::styled("   ", theme::dim()));
        }
        let span = if stage == Stage::Check && !hash_verified {
            // The image was not checked; say so rather than tick it off.
            Span::styled("– Check image (skipped)", theme::dim())
        } else if stage == Stage::Done && current == Stage::Done {
            if failed {
                Span::styled("! Failed", theme::danger())
            } else {
                Span::styled("✓ Done", theme::success())
            }
        } else if stage < current {
            Span::styled(format!("✓ {}", stage.label()), theme::success())
        } else if stage == current {
            Span::styled(format!("● {}", stage.label()), theme::accent())
        } else {
            Span::styled(format!("○ {}", stage.label()), theme::dim())
        };
        spans.push(span);
    }
    Line::from(spans)
}

/// Draw the four figures: how much, how fast, how long still, how long so
/// far.
fn render_figures(frame: &mut Frame, area: Rect, child: &WVState, now: Instant) {
    let write = child.write_hist();
    let unknown = || "–".to_owned();

    let (amount_label, amount, speed, time_left) = match child {
        WVState::Writing(st) => {
            let written = st.write_hist.bytes_encountered();
            let amount = match st.total_raw_bytes {
                Some(total) => format!("{} / {}", format_size(written), format_size(total)),
                None => format_size(written),
            };
            // For a compressed image only the amount read from the file is
            // known in advance, so the estimate goes by that.
            let (series, total) = match st.total_raw_bytes {
                Some(total) => (&st.write_hist, total),
                None => (&st.read_hist, st.input_file_bytes),
            };
            let speed = average_speed(series);
            let left = total.saturating_sub(series.bytes_encountered()) as f64 / speed;
            (
                "Written",
                amount,
                average_speed(&st.write_hist),
                format_duration(left),
            )
        }
        WVState::Verifying {
            verify_hist,
            total_write_bytes,
            ..
        } => {
            let done = verify_hist.bytes_encountered();
            let speed = average_speed(verify_hist);
            let left = total_write_bytes.saturating_sub(done) as f64 / speed;
            (
                "Verified",
                format!(
                    "{} / {}",
                    format_size(done),
                    format_size(*total_write_bytes)
                ),
                speed,
                format_duration(left),
            )
        }
        WVState::Finished {
            total_write_bytes, ..
        } => (
            "Written",
            format_size(*total_write_bytes),
            average_speed(write),
            unknown(),
        ),
    };
    let end = match child {
        WVState::Finished { finish_time, .. } => *finish_time,
        _ => now,
    };
    let elapsed = end.saturating_duration_since(write.start()).as_secs_f64();
    let speed = if speed.is_finite() && speed > 0.0 {
        format!("{}/s", format_size(speed as u64))
    } else {
        unknown()
    };

    let figures = [
        (amount_label, amount),
        ("Avg. speed", speed),
        ("Time left", time_left),
        ("Elapsed", format_duration(elapsed)),
    ];
    // One row of four, or two rows of two with a blank line between. In one
    // row the first figure is the longest, so it gets what the others leave.
    let per_row: u16 = if area.height >= 5 { 2 } else { 4 };
    let (first, other) = if per_row == 4 {
        (area.width.saturating_sub(3 * FIGURE_WIDTH), FIGURE_WIDTH)
    } else {
        (area.width / 2, area.width / 2)
    };
    for (i, (label, value)) in figures.into_iter().enumerate() {
        let i = i as u16;
        let column = i % per_row;
        let cell = Rect {
            x: area.x
                + if column == 0 {
                    0
                } else {
                    first + (column - 1) * other
                },
            y: area.y + (i / per_row) * 3,
            width: if column == 0 { first } else { other },
            height: 2,
        }
        .intersection(area);
        let room = (cell.width as usize).saturating_sub(1);
        frame.render_widget(
            Paragraph::new(vec![
                Line::styled(ellipsize_end(label, room), theme::dim()),
                Line::styled(ellipsize_end(&value, room), theme::bold()),
            ])
            .alignment(Alignment::Left),
            cell,
        );
    }
}
