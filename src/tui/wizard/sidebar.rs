//! The sidebar: one card per section showing what has been chosen, and the
//! Burn button.

use ratatui::{
    Frame,
    layout::{Alignment, Rect},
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
    /// Something is still missing. `focused` says whether it has the
    /// keyboard focus.
    Disabled {
        /// Whether the button has the keyboard focus.
        focused: bool,
    },
    /// Everything is in place; pressing it asks for confirmation.
    Ready {
        /// Whether the button has the keyboard focus.
        focused: bool,
    },
    /// A write is running or has ended; the text says where it stands.
    Busy(String),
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

    let [mut rest, burn_area] = split_rows_from_bottom(area, BURN_HEIGHT);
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

/// Draw the Burn button in whatever height `area` has.
fn render_burn(frame: &mut Frame, area: Rect, burn: &BurnButton) {
    if area.height == 0 {
        return;
    }
    let (label, solid, focused) = match burn {
        BurnButton::Disabled { focused } => ("Burn".to_owned(), false, *focused),
        BurnButton::Ready { focused } => ("Burn".to_owned(), true, *focused),
        BurnButton::Busy(text) => (text.clone(), true, false),
    };
    // The focus is shown with angle brackets, so it does not rely on colour.
    let label = if focused {
        format!("> {label} <")
    } else {
        label
    };
    let label = ellipsize_end(&label, (area.width as usize).saturating_sub(2));

    if solid {
        // A solid block: every row filled, the label on the middle one.
        let lines: Vec<Line> = (0..area.height)
            .map(|row| {
                if row == area.height / 2 {
                    Line::raw(label.clone())
                } else {
                    Line::raw("")
                }
            })
            .collect();
        frame.render_widget(
            Paragraph::new(lines)
                .alignment(Alignment::Center)
                .style(theme::accent_block()),
            area,
        );
    } else if area.height >= 3 {
        let block = Block::bordered()
            .border_type(BorderType::LightDoubleDashed)
            .border_style(theme::border(focused));
        let inner = block.inner(area);
        frame.render_widget(block, area);
        frame.render_widget(
            Paragraph::new(Line::styled(label, theme::dim())).alignment(Alignment::Center),
            inner,
        );
    } else {
        frame.render_widget(
            Paragraph::new(Line::styled(format!("[ {label} ]"), theme::dim()))
                .alignment(Alignment::Center),
            area,
        );
    }
}
