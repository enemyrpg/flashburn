//! The sidebar: one card per section showing what has been chosen, and the
//! Burn button.

use ratatui::{
    Frame,
    layout::{Alignment, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Paragraph},
};

use super::{
    chrome::{ellipsize_end, ellipsize_start, split_rows, split_rows_from_bottom, text_width},
    theme,
};

/// Height of a card in the full layout: two lines inside a border.
const CARD_HEIGHT: u16 = 4;

/// Height of the Burn button in the full layout.
const BURN_HEIGHT: u16 = 3;

/// Rows the sidebar takes in the compact layout: one per card and one for
/// the Burn button.
pub const COMPACT_HEIGHT: u16 = 4;

/// The mark at the right end of a card's title.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// The card's section is the one being worked on.
    Active,
    /// The section's choice is made and valid.
    Done,
    /// Nothing chosen yet.
    Todo,
}

impl Mark {
    fn span(self) -> Span<'static> {
        match self {
            Mark::Active => Span::styled("●", theme::accent()),
            Mark::Done => Span::styled("✓", theme::success()),
            Mark::Todo => Span::styled("○", theme::dim()),
        }
    }
}

/// What one sidebar card shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// The card's number and name, such as `1  IMAGE`.
    pub title: &'static str,
    /// The mark at the right end of the title.
    pub mark: Mark,
    /// Whether this is the active section, which gets the accent border.
    pub active: bool,
    /// The current choice, or a prompt to make one.
    pub main: String,
    /// A line of detail under it.
    pub detail: String,
    /// Whether `detail` is a path, which is shortened from its beginning
    /// rather than its end.
    pub detail_is_path: bool,
}

impl Card {
    /// The detail line shortened to `width` cells.
    fn short_detail(&self, width: usize) -> String {
        if self.detail_is_path {
            ellipsize_start(&self.detail, width)
        } else {
            ellipsize_end(&self.detail, width)
        }
    }
}

/// How the Burn button looks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BurnButton {
    /// Something is still missing: a dim box with the outline of the cards.
    Disabled {
        /// Whether the button has the keyboard focus.
        focused: bool,
    },
    /// Everything is in place: the one solid state. Pressing it asks for
    /// confirmation.
    Ready {
        /// Whether the button has the keyboard focus.
        focused: bool,
    },
    /// A write is running: an accent-coloured box with the text given, such
    /// as `Burning… 42%`.
    Burning(String),
    /// The write finished and verified: a green box.
    Done,
    /// The write failed: a red box.
    Failed,
}

/// Where the sidebar's parts were drawn, for mouse hit-testing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SidebarAreas {
    /// The three cards, in order.
    pub cards: [Rect; 3],
    /// The Burn button.
    pub burn: Rect,
}

/// Draw the sidebar into `area`. In the compact layout every card and the
/// button take one line each.
pub fn render_sidebar(
    frame: &mut Frame,
    area: Rect,
    cards: &[Card; 3],
    burn: &BurnButton,
    compact: bool,
) -> SidebarAreas {
    let mut areas = SidebarAreas::default();

    if compact {
        for (i, card) in cards.iter().enumerate() {
            let row = Rect {
                y: area.y + i as u16,
                height: 1,
                ..area
            }
            .intersection(area);
            areas.cards[i] = row;
            render_compact_card(frame, row, card);
        }
        let row = Rect {
            y: area.y + cards.len() as u16,
            height: 1,
            ..area
        }
        .intersection(area);
        areas.burn = row;
        render_burn(frame, row, burn);
        return areas;
    }

    // The button sits at the bottom of the sidebar, with one empty row under
    // it where there is room, and takes exactly the columns of the cards.
    let needed = cards.len() as u16 * CARD_HEIGHT + BURN_HEIGHT;
    let margin = u16::from(area.height > needed);
    let [above, _] = split_rows_from_bottom(area, margin);
    let [mut rest, burn_area] = split_rows_from_bottom(above, BURN_HEIGHT);
    for (i, card) in cards.iter().enumerate() {
        let [card_area, below] = split_rows(rest, CARD_HEIGHT);
        rest = below;
        areas.cards[i] = card_area;
        render_card(frame, card_area, card);
    }
    areas.burn = burn_area;
    render_burn(frame, burn_area, burn);
    areas
}

/// Draw one card with its border, title, mark and two lines.
fn render_card(frame: &mut Frame, area: Rect, card: &Card) {
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(theme::border(card.active))
        .title(Span::styled(format!(" {} ", card.title), theme::dim()))
        .title(
            Line::from(vec![Span::raw(" "), card.mark.span(), Span::raw(" ")])
                .alignment(Alignment::Right),
        );
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let inner = Rect {
        x: inner.x.saturating_add(1),
        width: inner.width.saturating_sub(2),
        ..inner
    };
    let width = inner.width as usize;
    let main_style = if card.mark == Mark::Done {
        theme::bold()
    } else {
        theme::plain()
    };
    frame.render_widget(
        Paragraph::new(vec![
            Line::styled(ellipsize_end(&card.main, width), main_style),
            Line::styled(card.short_detail(width), theme::dim()),
        ]),
        inner,
    );
}

/// Draw one card as a single line: mark, title and the current choice.
fn render_compact_card(frame: &mut Frame, area: Rect, card: &Card) {
    let title_style = if card.active {
        theme::accent()
    } else {
        theme::dim()
    };
    let head = format!(" {}  ", card.title);
    let room = (area.width as usize).saturating_sub(2 + text_width(&head));
    let text = if card.detail.is_empty() {
        card.main.clone()
    } else {
        let detail_room = room.saturating_sub(text_width(&card.main) + 3);
        format!("{} · {}", card.main, card.short_detail(detail_room.max(8)))
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::raw(" "),
            card.mark.span(),
            Span::styled(head, title_style),
            Span::raw(ellipsize_end(&text, room)),
        ])),
        area,
    );
}

/// Draw the Burn button into `area`: three rows in the full layout, one in
/// the compact one.
fn render_burn(frame: &mut Frame, area: Rect, burn: &BurnButton) {
    if area.height == 0 {
        return;
    }
    let room = (area.width as usize).saturating_sub(4);
    // The focus is shown with angle brackets, so it does not rely on colour.
    let focus = |label: &str, focused: bool| {
        if focused {
            format!("> {label} <")
        } else {
            label.to_owned()
        }
    };
    let boxed = area.height >= 3;

    match burn {
        BurnButton::Ready { focused } => {
            render_solid_button(frame, area, &focus("Burn ↵", *focused));
        }
        BurnButton::Disabled { focused } => {
            // The same outline as an inactive card, with a dim label.
            let label = Line::styled(ellipsize_end(&focus("Burn", *focused), room), theme::dim());
            if boxed {
                render_boxed_label(
                    frame,
                    area,
                    BorderType::Rounded,
                    theme::border(*focused),
                    label,
                );
            } else {
                // One row: only the sides of the outline fit.
                let side = Span::styled("│", theme::border(*focused));
                let edge = |x: u16| Rect {
                    x,
                    width: 1,
                    ..area
                };
                frame.render_widget(Paragraph::new(label).alignment(Alignment::Center), area);
                frame.render_widget(Paragraph::new(side.clone()), edge(area.x));
                frame.render_widget(Paragraph::new(side), edge(area.right().saturating_sub(1)));
            }
        }
        BurnButton::Burning(_) | BurnButton::Done | BurnButton::Failed => {
            // Not a button any more: a box shaped like the cards, saying how
            // the write is going.
            let (label, style) = match burn {
                BurnButton::Burning(text) => (text.as_str(), theme::accent()),
                BurnButton::Done => ("Done", theme::success().add_modifier(Modifier::BOLD)),
                _ => ("Failed", theme::danger()),
            };
            let label = Line::styled(ellipsize_end(label, room), style);
            if boxed {
                render_boxed_label(frame, area, BorderType::Rounded, style, label);
            } else {
                frame.render_widget(Paragraph::new(label).alignment(Alignment::Center), area);
            }
        }
    }
}

/// Draw the ready Burn button: a filled rectangle whose outline runs where
/// the border lines of the cards run.
///
/// A card's border is a thin line through the middle of its outermost cells.
/// Filling those cells completely would make the button look half a cell
/// larger than the cards on every side, so its edge is drawn with half-block
/// characters instead, and only the cells inside are filled.
fn render_solid_button(frame: &mut Frame, area: Rect, label: &str) {
    if area.width < 2 {
        return;
    }
    let inner_width = (area.width - 2) as usize;
    let edge = theme::button_edge();
    let fill = theme::button_fill();

    // The label centred in the fill, which is one row high.
    let label = ellipsize_end(label, inner_width.saturating_sub(2));
    let pad = inner_width - text_width(&label);
    let middle = Line::from(vec![
        Span::styled("▐", edge),
        Span::styled(
            format!(
                "{}{label}{}",
                " ".repeat(pad / 2),
                " ".repeat(pad - pad / 2)
            ),
            fill,
        ),
        Span::styled("▌", edge),
    ]);

    let lines = if area.height >= 3 {
        let mut lines = vec![Line::styled(format!("▗{}▖", "▄".repeat(inner_width)), edge)];
        // Any extra rows between the edges are plain fill.
        for row in 1..area.height - 1 {
            if row == area.height / 2 {
                lines.push(middle.clone());
            } else {
                lines.push(Line::from(vec![
                    Span::styled("▐", edge),
                    Span::styled(" ".repeat(inner_width), fill),
                    Span::styled("▌", edge),
                ]));
            }
        }
        lines.push(Line::styled(format!("▝{}▘", "▀".repeat(inner_width)), edge));
        lines
    } else {
        // A single row has no room for a top and a bottom edge.
        vec![middle]
    };
    frame.render_widget(Paragraph::new(lines), area);
}

/// Draw a bordered box filling `area` with `label` centred on its middle
/// row.
fn render_boxed_label(
    frame: &mut Frame,
    area: Rect,
    border_type: BorderType,
    border_style: Style,
    label: Line,
) {
    let block = Block::bordered()
        .border_type(border_type)
        .border_style(border_style);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let middle = Rect {
        y: inner.y + inner.height / 2,
        height: 1,
        ..inner
    }
    .intersection(inner);
    frame.render_widget(Paragraph::new(label).alignment(Alignment::Center), middle);
}
