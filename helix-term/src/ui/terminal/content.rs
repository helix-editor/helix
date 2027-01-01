//! Turns what is in the terminal emulator into text for a document, or draws it.

use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::{
        cell::{Cell, Flags},
        color::Colors,
        Term, TermMode,
    },
    vte::ansi::{Color as AnsiColor, NamedColor, Rgb},
};
use helix_core::{Change, Tendril};
use helix_view::graphics::{Color, Modifier, Rect, Style, UnderlineStyle};
use tui::buffer::Buffer as Surface;

/// The scrollback and the screen as text. Lines that the terminal wrapped are in one piece, and
/// every line ends with a line break.
#[derive(Debug, Default, PartialEq)]
pub struct Content {
    pub text: String,
    /// The char index that each style starts at.
    pub styles: Vec<(usize, Style)>,
    /// The char index of the program's cursor.
    pub cursor: usize,
    /// The char index of the first line that is shown.
    pub top: usize,
}

/// Whether the cell looks like nothing was ever written to it.
fn is_blank(cell: &Cell) -> bool {
    matches!(cell.c, ' ' | '\t' | '\0')
        && cell.bg == AnsiColor::Named(NamedColor::Background)
        && !cell
            .flags
            .intersects(Flags::INVERSE | Flags::ALL_UNDERLINES | Flags::STRIKEOUT)
        && cell.zerowidth().is_none_or(|chars| chars.is_empty())
}

/// Whether the cell only belongs to a wide character in the cell before it or on the next line.
fn is_spacer(cell: &Cell) -> bool {
    let spacers = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
    cell.flags.intersects(spacers)
}

/// The character to show for the cell. Tabs are only in their first cell, the others are spaces.
fn cell_char(cell: &Cell) -> char {
    if cell.c.is_control() {
        ' '
    } else {
        cell.c
    }
}

impl Content {
    pub fn read<T>(term: &Term<T>) -> Self {
        let grid = term.grid();
        let cursor = grid.cursor.point;
        let columns = grid.columns();
        let line_length = |line: Line| {
            let row = &grid[line];
            if row[Column(columns - 1)].flags.contains(Flags::WRAPLINE) {
                return columns;
            }
            let mut cells = row[..].iter();
            let length = cells
                .rposition(|cell| !is_blank(cell))
                .map_or(0, |last| last + 1);
            // the cursor can be after trailing spaces
            if line == cursor.line {
                length.max(cursor.column.0)
            } else {
                length
            }
        };
        let last_line = (cursor.line.0..grid.screen_lines() as i32)
            .rev()
            .find(|&line| line_length(Line(line)) > 0)
            .unwrap_or(cursor.line.0);
        let top_line = -(grid.display_offset() as i32);

        let mut content = Self::default();
        let mut chars = 0;
        let mut style = Style::default();
        // comparing the attributes is cheaper than making a style for each cell
        let mut attributes = None;
        for line in grid.topmost_line().0..=last_line {
            if line == top_line {
                content.top = chars;
            }
            let line = Line(line);
            let row = &grid[line];
            let length = line_length(line);
            for column in 0..length {
                if line == cursor.line && column == cursor.column.0 {
                    content.cursor = chars;
                }
                let cell = &row[Column(column)];
                if is_spacer(cell) {
                    continue;
                }
                let current = (cell.fg, cell.bg, cell.flags, cell.underline_color());
                if attributes != Some(current) {
                    attributes = Some(current);
                    let new = cell_style(cell, term.colors());
                    if new != style {
                        style = new;
                        content.styles.push((chars, style));
                    }
                }
                content.text.push(cell_char(cell));
                chars += 1;
                for &char in cell.zerowidth().unwrap_or_default() {
                    content.text.push(char);
                    chars += 1;
                }
            }
            if line == cursor.line && length <= cursor.column.0 {
                content.cursor = chars;
            }
            let is_wrapped = length > 0 && row[Column(length - 1)].flags.contains(Flags::WRAPLINE);
            if !is_wrapped || line.0 == last_line {
                if style != Style::default() {
                    style = Style::default();
                    attributes = None;
                    content.styles.push((chars, style));
                }
                content.text.push('\n');
                chars += 1;
            }
        }
        content
    }
}

/// The edits that turn `old` into `new`. Text that was scrolled out at the start, kept or added at
/// the end is recognized, so that selections can stay where they are.
pub fn diff(old: &str, new: &str) -> Vec<Change> {
    if old == new {
        return Vec::new();
    }
    let common_prefix = |old: &str, new: &str| {
        let pairs = old.bytes().zip(new.bytes());
        let mut length = pairs.take_while(|(old, new)| old == new).count();
        while !old.is_char_boundary(length) || !new.is_char_boundary(length) {
            length -= 1;
        }
        length
    };

    // Find what is now the start of the text if lines were dropped from the scrollback.
    let mut dropped = 0;
    let head_end = new
        .match_indices('\n')
        .map(|(index, _)| index + 1)
        .take(5)
        .last()
        .unwrap_or(0);
    let head = &new[..head_end];
    if !old.starts_with(head) && !head.trim().is_empty() {
        let is_line_start = |&index: &usize| index > 0 && old.as_bytes()[index - 1] == b'\n';
        let mut matches = old.match_indices(head).map(|(index, _)| index);
        dropped = matches.find(is_line_start).unwrap_or(0);
    }

    let kept = &old[dropped..];
    let prefix = common_prefix(kept, new);
    let (old_rest, new_rest) = (&kept[prefix..], &new[prefix..]);
    let mut suffix = old_rest
        .bytes()
        .rev()
        .zip(new_rest.bytes().rev())
        .take_while(|(old, new)| old == new)
        .count();
    while !old_rest.is_char_boundary(old_rest.len() - suffix)
        || !new_rest.is_char_boundary(new_rest.len() - suffix)
    {
        suffix -= 1;
    }
    let deleted = &old_rest[..old_rest.len() - suffix];
    let inserted = &new_rest[..new_rest.len() - suffix];

    let dropped_chars = old[..dropped].chars().count();
    let start = dropped_chars + kept[..prefix].chars().count();
    let end = start + deleted.chars().count();
    let text = (!inserted.is_empty()).then(|| Tendril::from(inserted));
    if start == dropped_chars && dropped > 0 {
        // the edits are next to each other
        return vec![(0, end, text)];
    }
    let mut changes = Vec::new();
    if dropped > 0 {
        changes.push((0, dropped_chars, None));
    }
    if start < end || text.is_some() {
        changes.push((start, end, text));
    }
    changes
}

/// Returns `None` for the default colors.
fn color(color: AnsiColor, colors: &Colors) -> Option<Color> {
    let index = match color {
        AnsiColor::Spec(Rgb { r, g, b }) => return Some(Color::Rgb(r, g, b)),
        AnsiColor::Indexed(index) => index as usize,
        AnsiColor::Named(name) => match name {
            NamedColor::DimBlack => 0,
            NamedColor::DimRed => 1,
            NamedColor::DimGreen => 2,
            NamedColor::DimYellow => 3,
            NamedColor::DimBlue => 4,
            NamedColor::DimMagenta => 5,
            NamedColor::DimCyan => 6,
            NamedColor::DimWhite => 7,
            NamedColor::BrightForeground | NamedColor::DimForeground => {
                NamedColor::Foreground as usize
            }
            name => name as usize,
        },
    };
    // programs can change the palette
    if let Some(Rgb { r, g, b }) = colors[index] {
        return Some(Color::Rgb(r, g, b));
    }
    Some(match index {
        0 => Color::Black,
        1 => Color::Red,
        2 => Color::Green,
        3 => Color::Yellow,
        4 => Color::Blue,
        5 => Color::Magenta,
        6 => Color::Cyan,
        7 => Color::LightGray,
        8 => Color::Gray,
        9 => Color::LightRed,
        10 => Color::LightGreen,
        11 => Color::LightYellow,
        12 => Color::LightBlue,
        13 => Color::LightMagenta,
        14 => Color::LightCyan,
        15 => Color::White,
        16..=255 => Color::Indexed(index as u8),
        _ => return None,
    })
}

fn cell_style(cell: &Cell, colors: &Colors) -> Style {
    let mut style = Style {
        fg: color(cell.fg, colors),
        bg: color(cell.bg, colors),
        ..Default::default()
    };
    for (flag, modifier) in [
        (Flags::BOLD, Modifier::BOLD),
        (Flags::DIM, Modifier::DIM),
        (Flags::ITALIC, Modifier::ITALIC),
        (Flags::INVERSE, Modifier::REVERSED),
        (Flags::HIDDEN, Modifier::HIDDEN),
        (Flags::STRIKEOUT, Modifier::CROSSED_OUT),
    ] {
        if cell.flags.contains(flag) {
            style.add_modifier.insert(modifier);
        }
    }
    for (flag, underline) in [
        (Flags::UNDERLINE, UnderlineStyle::Line),
        (Flags::DOUBLE_UNDERLINE, UnderlineStyle::DoubleLine),
        (Flags::UNDERCURL, UnderlineStyle::Curl),
        (Flags::DOTTED_UNDERLINE, UnderlineStyle::Dotted),
        (Flags::DASHED_UNDERLINE, UnderlineStyle::Dashed),
    ] {
        if cell.flags.contains(flag) {
            style.underline_style = Some(underline);
            style.underline_color = cell.underline_color().and_then(|c| color(c, colors));
        }
    }
    style
}

/// Draws the screen as the program left it.
pub fn render<T>(term: &Term<T>, area: Rect, surface: &mut Surface, text_style: Style) {
    let offset = term.grid().display_offset() as i32;
    let mut symbol = String::new();
    for item in term.grid().display_iter() {
        let (column, row) = (item.point.column.0 as u16, item.point.line.0 + offset);
        if is_spacer(item.cell) || column >= area.width || row < 0 || row >= area.height as i32 {
            continue;
        }
        symbol.clear();
        symbol.push(cell_char(item.cell));
        // Joined emoji have a cell each in the emulator, but the outer terminal could merge them.
        let combining = item.cell.zerowidth().unwrap_or_default();
        symbol.extend(combining.iter().filter(|&&char| char != '\u{200d}'));
        let is_wide = item.cell.flags.contains(Flags::WIDE_CHAR);
        if is_wide && column + 1 >= area.width {
            continue;
        }
        surface.set_grapheme(
            area.x + column,
            area.y + row as u16,
            &symbol,
            1 + is_wide as usize,
            text_style.patch(cell_style(item.cell, term.colors())),
        );
    }
}

/// The column and row of the cursor on the screen, if it's shown.
pub fn cursor<T>(term: &Term<T>) -> Option<(u16, u16)> {
    let is_shown = term.mode().contains(TermMode::SHOW_CURSOR) && term.grid().display_offset() == 0;
    let point = term.grid().cursor.point;
    is_shown.then_some((point.column.0 as u16, point.line.0 as u16))
}

#[cfg(test)]
mod tests {
    use super::super::process::Size;
    use super::*;
    use alacritty_terminal::{
        event::VoidListener,
        term::Config,
        vte::ansi::{Processor, StdSyncHandler},
    };
    use helix_core::{Rope, Transaction};

    fn terminal(columns: u16, rows: u16, scrollback: usize, output: &str) -> Term<VoidListener> {
        let config = Config {
            scrolling_history: scrollback,
            ..Default::default()
        };
        let mut term = Term::new(config, &Size::new(columns, rows), VoidListener);
        write(&mut term, output);
        term
    }

    fn write(term: &mut Term<VoidListener>, output: &str) {
        Processor::<StdSyncHandler>::new().advance(term, output.as_bytes());
    }

    fn rest(content: &Content, index: usize) -> String {
        content.text.chars().skip(index).collect()
    }

    #[test]
    fn reads_text() {
        let content = Content::read(&terminal(10, 4, 100, "a\r\n\r\n  b  \r\n$ "));
        assert_eq!(content.text, "a\n\n  b\n$ \n");
        assert_eq!(rest(&content, content.cursor), "\n");
        assert_eq!(content.top, 0);
        assert!(content.styles.is_empty());

        // an empty terminal
        let content = Content::read(&terminal(10, 4, 100, ""));
        assert_eq!((content.text.as_str(), content.cursor), ("\n", 0));

        // text below the cursor
        let content = Content::read(&terminal(10, 4, 100, "a\r\nbcd\r\ne\x1b[2;2H"));
        assert_eq!(content.text, "a\nbcd\ne\n");
        assert_eq!(rest(&content, content.cursor), "cd\ne\n");

        // tabs look like they did
        let content = Content::read(&terminal(20, 4, 100, "a\tb"));
        assert_eq!(content.text, "a       b\n");
    }

    #[test]
    fn joins_wrapped_lines() {
        let content = Content::read(&terminal(5, 2, 100, "0123456789abc\r\nx"));
        assert_eq!(content.text, "0123456789abc\nx\n");
        // the screen starts in the middle of the line
        assert_eq!(rest(&content, content.top), "abc\nx\n");

        // a line that fits exactly
        let content = Content::read(&terminal(5, 4, 100, "01234\r\nx"));
        assert_eq!(content.text, "01234\nx\n");
        let content = Content::read(&terminal(5, 4, 100, "01234"));
        assert_eq!(content.text, "01234\n");

        // wide characters that don't fit at the end of a line, and combining ones
        let content = Content::read(&terminal(5, 4, 100, "0123世界e\u{301}!"));
        assert_eq!(content.text, "0123世界e\u{301}!\n");
        assert_eq!(rest(&content, content.cursor), "\n");
    }

    #[test]
    fn reads_styles() {
        let content = Content::read(&terminal(
            20,
            4,
            100,
            "a\x1b[31mred\x1b[0;1;48;5;200mx\x1b[0m\r\n\x1b[38;2;1;2;3my\x1b[4:3mz\x1b[7m  ",
        ));
        assert_eq!(content.text, "aredx\nyz  \n");
        let style = Style::default();
        let rgb = style.fg(Color::Rgb(1, 2, 3));
        let curl = rgb.underline_style(UnderlineStyle::Curl);
        assert_eq!(
            content.styles,
            [
                (1, style.fg(Color::Red)),
                (
                    4,
                    style.bg(Color::Indexed(200)).add_modifier(Modifier::BOLD)
                ),
                (5, style),
                (6, rgb),
                (7, curl),
                (8, curl.add_modifier(Modifier::REVERSED)),
                (10, style),
            ]
        );
    }

    #[test]
    fn diffs() {
        for (old, new, expected) in [
            ("\n", "\n", vec![]),
            ("\n", "a\n", vec![(0, 0, Some("a"))]),
            ("é$ \n", "é$ ls\nx\n$ \n", vec![(3, 3, Some("ls\nx\n$ "))]),
            ("a\nb\nc\n", "a\nx\nc\n", vec![(2, 3, Some("x"))]),
            ("a\nb\n", "a\n", vec![(2, 4, None)]),
            // characters that share bytes
            ("aé\n", "aè\n", vec![(1, 2, Some("è"))]),
            // lines that were dropped at the start
            (
                "1\n2\n3\n4\n5\n6\n7\n8\n",
                "3\n4\n5\n6\n7\n8\n9\n",
                vec![(0, 4, None), (16, 16, Some("9\n"))],
            ),
            ("11\n1\n2\n3\n4\n5\n", "1\n2\n3\n4\n5\n", vec![(0, 3, None)]),
            // nothing in common
            ("a\nb\n", "c\nd\n", vec![(0, 3, Some("c\nd"))]),
        ] {
            let changes = diff(old, new);
            let found: Vec<_> = changes
                .iter()
                .map(|(from, to, text)| (*from, *to, text.as_deref()))
                .collect();
            assert_eq!(found, expected, "{old:?} {new:?}");
            let mut text = Rope::from(old);
            assert!(Transaction::change(&text, changes.into_iter()).apply(&mut text));
            assert_eq!(text, new);
        }
    }

    #[test]
    fn diff_follows_the_scrollback() {
        let mut term = terminal(10, 3, 10, "");
        let mut text = Rope::from(Content::read(&term).text);
        for step in 0..30 {
            for line in 0..step % 4 {
                write(&mut term, &format!("{step} {line}\r\n"));
            }
            let old = text.to_string();
            let new = Content::read(&term).text;
            let changes = diff(&old, &new);
            // never replaces lines that are still there
            let inserted: usize = changes
                .iter()
                .filter_map(|(_, _, text)| text.as_ref())
                .map(|text| text.matches('\n').count())
                .sum();
            assert!(inserted <= step % 4, "{old:?} {new:?} {changes:?}");
            assert!(Transaction::change(&text, changes.into_iter()).apply(&mut text));
            assert_eq!(text, new);
        }
    }
}
