//! Marking the matches of a search on the screen.
//!
//! felis marks a match with a dark colour of its own behind the text the
//! program coloured, which a light theme's dark text cannot be read on, and
//! takes no other colour. Until it does, the matches are marked in a copy of
//! the screen, which felis then draws as it would the session's own.

use std::num::{NonZeroU16, NonZeroU32};

use felis_client_core::Selection;
use felis_grid::{AttrFlags, Attributes, Cell, ClusterText, Color, ScreenBuffer};
use felis_render_core::overlay::SearchHitSpan;

const TEXT: Color = Color::Rgb(0x00, 0x00, 0x00);
const MATCH: Color = Color::Rgb(0xff, 0xd8, 0x66);
const CURRENT: Color = Color::Rgb(0xff, 0x95, 0x3d);
/// felis draws a selection's dark ground over a mark's.
const SELECTED_TEXT: Color = Color::Rgb(0xff, 0xff, 0xff);

/// `screen` as it is shown, without its history, with `matches` marked so
/// that they can be read under `selection` too. Every row of it is damaged,
/// so felis draws it whole.
pub fn marked(
    screen: &ScreenBuffer,
    matches: &[SearchHitSpan],
    selection: Option<Selection>,
) -> ScreenBuffer {
    let mut copy = ScreenBuffer::with_scrollback(screen.rows(), screen.cols(), 0);
    copy_tables(screen, &mut copy);
    for row in 0..screen.rows() {
        let mut cells = vec![Cell::BLANK; usize::from(screen.cols())];
        for (cell, shown) in cells.iter_mut().zip(screen.row_content(row).unwrap_or(&[])) {
            *cell = *shown;
        }
        for cell in &mut cells {
            cell.style = copy.style_table_mut().intern(*screen.style(cell.style));
        }
        copy.write_row_cells(row, &cells);
        copy.set_soft_wrap(row, screen.row_soft_wrap_continued(row));
    }
    for span in matches {
        for col in span.col_start..span.col_end.min(screen.cols()) {
            let Some(cell) = screen.cell(span.row, col) else {
                break;
            };
            // A selection covers both halves of a wide character it is on.
            let (first, last) = screen.char_span(span.row, col);
            let selected = selection
                .is_some_and(|it| it.contains(span.row, first) || it.contains(span.row, last));
            let text = if selected { SELECTED_TEXT } else { TEXT };
            let ground = if span.is_current { CURRENT } else { MATCH };
            let marked = mark(*screen.style(cell.style), text, ground);
            let style = copy.style_table_mut().intern(marked);
            copy.set_cell(span.row, col, Cell { style, ..*cell });
        }
    }
    let cursor = screen.cursor();
    // Refused only for a cursor off the screen, which is not drawn.
    let _ = copy.set_cursor_state(
        cursor.row,
        cursor.col,
        cursor.visible,
        screen.cursor_style(),
        screen.cursor_blink(),
    );
    copy
}

/// The tables a cell names its cluster, link and sizing in, each at the
/// same place in the copy.
fn copy_tables(screen: &ScreenBuffer, copy: &mut ScreenBuffer) {
    for id in (1..=screen.cluster_count()).filter_map(|id| NonZeroU32::new(id.try_into().ok()?)) {
        if let Some(text) = screen.cluster_str(id).and_then(ClusterText::new) {
            copy.install_cluster(id, text);
        }
    }
    for id in (1..=screen.hyperlink_count()).filter_map(|id| NonZeroU16::new(id.try_into().ok()?)) {
        if let Some(link) = screen.hyperlink(id) {
            copy.install_hyperlink(id, link.clone());
        }
    }
    for id in (1..=screen.sizing_count()).filter_map(|id| NonZeroU16::new(id.try_into().ok()?)) {
        if let Some(sizing) = screen.sizing_by_handle(id) {
            copy.install_sizing(*sizing);
        }
    }
}

const fn mark(shown: Attributes, text: Color, ground: Color) -> Attributes {
    Attributes {
        fg: text,
        bg: ground,
        flags: shown
            .flags
            .difference(AttrFlags::REVERSE.union(AttrFlags::FAINT)),
        ..shown
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use felis_client_core::GridPos;
    use felis_client_core::config::EffectiveConfig;
    use felis_grid::Grapheme;
    use felis_render_core::appearance::{CellAppearance, RowCells, RowFrame, resolve_cell};
    use felis_render_core::contrast::contrast_ratio;
    use felis_render_core::palette::{ResolvedTheme, Theme};

    use super::*;
    use crate::{settings, themes};

    /// WCAG's AA for text.
    const READABLE: f32 = 4.5;

    fn screen(text: &str, attributes: Attributes) -> ScreenBuffer {
        let mut screen = ScreenBuffer::with_scrollback(2, 10, 0);
        let style = screen.style_table_mut().intern(attributes);
        for (col, byte) in (0..).zip(text.bytes()) {
            let cell = Cell {
                grapheme: Grapheme::Ascii(byte),
                style,
                ..Cell::BLANK
            };
            screen.set_cell(1, col, cell);
        }
        screen
    }

    fn found(col_start: u16, col_end: u16, is_current: bool) -> SearchHitSpan {
        SearchHitSpan {
            row: 1,
            col_start,
            col_end,
            is_current,
        }
    }

    fn look(
        screen: &ScreenBuffer,
        theme: &ResolvedTheme,
        col: u16,
        reverse: bool,
    ) -> CellAppearance {
        let cells = RowCells::of_screen(screen, 1).unwrap();
        resolve_cell(&cells, &RowFrame::plain(reverse), theme, col)
    }

    fn drawn_in(theme: &str) -> ResolvedTheme {
        let colors = themes::colors(theme, Path::new("")).unwrap();
        let look = settings::look(&colors.under(&EffectiveConfig::default()));
        ResolvedTheme::new(&Theme::from_config(&look.theme))
    }

    #[test]
    fn found_text_is_readable_in_every_theme_however_the_program_drew_it() {
        let drawn = [
            Attributes::default(),
            Attributes {
                flags: AttrFlags::REVERSE,
                ..Attributes::default()
            },
            Attributes {
                flags: AttrFlags::FAINT,
                ..Attributes::default()
            },
            Attributes {
                fg: Color::Indexed(3),
                bg: Color::Indexed(0),
                ..Attributes::default()
            },
        ];
        for name in themes::names(Path::new("")) {
            let theme = drawn_in(&name);
            for attributes in drawn {
                for (current, reverse) in
                    [(false, false), (true, false), (false, true), (true, true)]
                {
                    let marked = marked(&screen("tide", attributes), &[found(0, 4, current)], None);
                    let look = look(&marked, &theme, 0, reverse);
                    let ratio = contrast_ratio(look.fg, look.bg);
                    assert!(
                        ratio >= READABLE,
                        "{name}, {attributes:?}, current {current}: {ratio}"
                    );
                }
            }
        }
    }

    #[test]
    fn found_text_is_readable_where_it_is_selected() {
        let theme = drawn_in("Dawnfox");
        let mut selection = Selection::new(GridPos { row: 1, col: 0 });
        selection.extend(GridPos { row: 1, col: 1 });
        for current in [false, true] {
            let marked = marked(
                &screen("tide", Attributes::default()),
                &[found(0, 4, current)],
                Some(selection),
            );
            let cells = RowCells::of_screen(&marked, 1).unwrap();
            let frame = RowFrame {
                selection: Some((0, 1)),
                ..RowFrame::plain(false)
            };
            for col in 0..4 {
                let look = resolve_cell(&cells, &frame, &theme, col);
                let ratio = contrast_ratio(look.fg, look.bg);
                assert!(
                    ratio >= READABLE,
                    "current {current}, column {col}: {ratio}"
                );
            }
        }
    }

    #[test]
    fn the_match_shown_is_told_from_the_others() {
        let theme = drawn_in("Dawnfox");
        let marked = marked(
            &screen("tide tide", Attributes::default()),
            &[found(0, 4, false), found(5, 9, true)],
            None,
        );
        let ground = look(&marked, &theme, 4, false).bg;
        let other = look(&marked, &theme, 0, false).bg;
        let current = look(&marked, &theme, 5, false).bg;
        assert_ne!(other, current);
        assert_ne!(other, ground);
        assert_ne!(current, ground);
    }

    #[test]
    fn what_was_not_found_is_drawn_as_it_was() {
        let theme = drawn_in("Dawnfox");
        let red = Attributes {
            fg: Color::Indexed(1),
            flags: AttrFlags::BOLD,
            ..Attributes::default()
        };
        let screen = screen("high tide", red);
        let marked = marked(&screen, &[found(5, 9, true)], None);
        for col in 0..5 {
            assert_eq!(
                look(&marked, &theme, col, false),
                look(&screen, &theme, col, false),
                "column {col}"
            );
        }
        for col in 0..10 {
            let graphemes = [&marked, &screen].map(|it| it.cell(1, col).unwrap().grapheme);
            assert_eq!(graphemes[0], graphemes[1], "column {col}");
        }
        assert_eq!(marked.cursor(), screen.cursor());
    }

    #[test]
    fn text_a_program_hides_stays_hidden_when_found() {
        let concealed = Attributes {
            flags: AttrFlags::CONCEAL,
            ..Attributes::default()
        };
        let marked = marked(&screen("secret", concealed), &[found(0, 6, true)], None);
        assert!(!look(&marked, &drawn_in("Dawnfox"), 0, false).glyph_visible);
    }

    #[test]
    fn a_cluster_a_link_and_a_size_are_carried_over() {
        let mut screen = ScreenBuffer::with_scrollback(2, 10, 0);
        // Ids arrive out of order, so one may stand without those below it.
        let id = NonZeroU32::new(2).unwrap();
        assert!(screen.install_cluster(id, ClusterText::new("e\u{301}").unwrap()));
        let link = NonZeroU16::new(2).unwrap();
        assert!(screen.install_hyperlink(
            link,
            felis_grid::HyperlinkEntry {
                uri: felis_grid::LinkText::new("https://example.com").unwrap(),
                id: None,
            }
        ));
        let sizing = felis_grid::Sizing::default();
        let handle = screen.install_sizing(sizing);
        screen.set_cell(
            1,
            0,
            Cell {
                grapheme: Grapheme::Cluster(id),
                link: Some(link),
                sizing: handle,
                ..Cell::BLANK
            },
        );
        let marked = marked(&screen, &[found(0, 1, true)], None);
        assert_eq!(marked.cell(1, 0).unwrap().grapheme, Grapheme::Cluster(id));
        assert_eq!(marked.cluster_str(id), Some("e\u{301}"));
        assert_eq!(marked.cell(1, 0).unwrap().link, Some(link));
        assert_eq!(marked.hyperlink(link), screen.hyperlink(link));
        assert_eq!(marked.cell_sizing(1, 0), Some(&sizing));
    }

    #[test]
    fn every_row_is_drawn_anew() {
        let marked = marked(&ScreenBuffer::with_scrollback(3, 10, 0), &[], None);
        assert_eq!(marked.damage().dirty_rows().collect::<Vec<_>>(), [0, 1, 2]);
    }
}
