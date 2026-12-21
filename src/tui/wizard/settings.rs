//! Placeholder for the Settings step, which is not built yet.

use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph, Wrap},
};

use super::state::SourceImage;
use crate::util::device::WriteTarget;

/// Title of the placeholder, also used by tests to recognise it.
pub const PLACEHOLDER_TITLE: &str = " Settings (placeholder) ";

/// Draw a clearly labelled stand-in for the Settings step.
///
/// It summarises what has been picked so far and states that nothing can be
/// written from here.
pub fn render_placeholder(
    frame: &mut Frame,
    area: Rect,
    source: Option<&SourceImage>,
    target: Option<&WriteTarget>,
) {
    let dim = Style::new().fg(Color::DarkGray);
    let bold = Style::new().add_modifier(Modifier::BOLD);

    let source_line = match source {
        Some(s) => format!("{}  ({})", s.path.display(), s.describe()),
        None => "none selected".into(),
    };
    let target_line = match target {
        Some(t) => format!("{}  ({}, {})", t.devnode.display(), t.model, t.size),
        None => "none selected".into(),
    };

    let text = vec![
        Line::styled(
            "PLACEHOLDER: the Settings step has not been built yet.",
            Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
        ),
        Line::from("Nothing can be written to a disk from the wizard in this version."),
        Line::default(),
        Line::from(vec![
            Span::styled("Source: ", dim),
            Span::styled(source_line, bold),
        ]),
        Line::from(vec![
            Span::styled("Target: ", dim),
            Span::styled(target_line, bold),
        ]),
        Line::default(),
        Line::from("To burn this image now, quit and use the `burn` subcommand."),
    ];

    frame.render_widget(
        Paragraph::new(text)
            .wrap(Wrap { trim: false })
            .block(Block::bordered().title(PLACEHOLDER_TITLE)),
        area,
    );
}
