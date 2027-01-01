//! Lists the changes to the file tree and asks whether to make them.

use helix_core::unicode::width::UnicodeWidthChar;
use helix_view::{graphics::Rect, input::MouseEventKind};
use tui::{
    buffer::Buffer as Surface,
    widgets::{Block, Widget as _},
};

use super::{request, Op, Request};
use crate::{
    compositor::{Component, Compositor, Context, Event, EventResult},
    ctrl, key,
    ui::EditorView,
};

pub const ID: &str = "file-tree-confirm";

#[derive(Debug, PartialEq, Eq)]
pub struct Line {
    verb: &'static str,
    text: String,
    is_deletion: bool,
}

impl Line {
    pub fn new(verb: &'static str, text: String, is_deletion: bool) -> Self {
        Self {
            verb,
            text,
            is_deletion,
        }
    }
}

pub struct Confirm {
    ops: Vec<Op>,
    lines: Vec<Line>,
    /// Whether the pane is closed afterwards.
    close: bool,
    /// The first row that is shown, and the number of rows that fit.
    scroll: usize,
    height: usize,
}

/// Breaks text into rows, so that no part of a path is hidden.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut rows = vec![String::new()];
    let mut used = 0;
    for c in text.chars() {
        let char_width = c.width().unwrap_or(0);
        if used + char_width > width && used > 0 {
            rows.push(String::new());
            used = 0;
        }
        rows.last_mut().unwrap().push(c);
        used += char_width;
    }
    rows
}

impl Confirm {
    pub fn new(ops: Vec<Op>, lines: Vec<Line>, close: bool) -> Self {
        Self {
            ops,
            lines,
            close,
            scroll: 0,
            height: 1,
        }
    }

    fn scroll_by(&mut self, rows: isize) -> EventResult {
        // the end is only known when the rows are laid out
        self.scroll = self.scroll.saturating_add_signed(rows);
        EventResult::Consumed(None)
    }

    fn close_with(
        &mut self,
        callback: impl FnOnce(&mut Compositor, &mut Context) + 'static,
    ) -> EventResult {
        EventResult::Consumed(Some(Box::new(move |compositor, cx| {
            compositor.remove(ID);
            callback(compositor, cx);
        })))
    }

    fn apply(&mut self) -> EventResult {
        let ops = std::mem::take(&mut self.ops);
        let lines = std::mem::take(&mut self.lines);
        let close = self.close;
        self.close_with(move |compositor, cx| {
            if let Some(view) = compositor.find::<EditorView>() {
                view.file_tree.apply(cx, &ops, &lines, close);
            }
        })
    }
}

impl Component for Confirm {
    fn handle_event(&mut self, event: &Event, _cx: &mut Context) -> EventResult {
        let page = self.height as isize;
        match event {
            Event::Key(key) => match *key {
                key!('y') => self.apply(),
                key!('n') | key!('q') | key!(Esc) | ctrl!('c') => self.close_with(|_, cx| {
                    cx.editor
                        .set_status("Nothing was changed on the disk, your edits are still there")
                }),
                key!('d') if self.close => self.close_with(|compositor, cx| {
                    request(compositor, cx.editor, Request::Discard);
                    cx.editor.set_status("Dropped the changes to the file tree");
                }),
                key!('j') | key!(Down) => self.scroll_by(1),
                key!('k') | key!(Up) => self.scroll_by(-1),
                key!(PageDown) | ctrl!('f') => self.scroll_by(page),
                key!(PageUp) | ctrl!('b') => self.scroll_by(-page),
                ctrl!('d') => self.scroll_by(page / 2),
                ctrl!('u') => self.scroll_by(-page / 2),
                // There is no default, so that nothing is deleted by accident.
                _ => EventResult::Consumed(None),
            },
            Event::Mouse(event) => match event.kind {
                MouseEventKind::ScrollDown => self.scroll_by(3),
                MouseEventKind::ScrollUp => self.scroll_by(-3),
                _ => EventResult::Consumed(None),
            },
            Event::Paste(_) => EventResult::Consumed(None),
            _ => EventResult::Ignored(None),
        }
    }

    fn render(&mut self, area: Rect, surface: &mut Surface, cx: &mut Context) {
        const VERB_WIDTH: usize = 8;
        let theme = &cx.editor.theme;
        let text_style = theme.get("ui.text");
        let error_style = theme.get("error");

        let footer = match (self.close, self.ops.len()) {
            (true, _) => "y: apply and close   d: discard and close   n: keep editing",
            _ => "y: apply   n: keep editing",
        };
        let warning = self
            .lines
            .iter()
            .any(|line| line.is_deletion)
            .then_some("Deleting is permanent, there is no trash.");

        // 2 for the borders and 2 for the padding
        let max_width = (area.width as usize * 9 / 10)
            .clamp(1, 100)
            .saturating_sub(4);
        let text_width = max_width.saturating_sub(VERB_WIDTH).max(1);
        let mut rows = Vec::new();
        for line in &self.lines {
            let style = if line.is_deletion {
                error_style
            } else {
                text_style
            };
            for (index, text) in wrap(&line.text, text_width).into_iter().enumerate() {
                let verb = if index == 0 { line.verb } else { "" };
                rows.push((format!("{verb:<VERB_WIDTH$}{text}"), style));
            }
        }
        let max_height = (area.height as usize).saturating_sub(1);
        let footer = wrap(footer, max_width);
        let warning = warning.map_or_else(Vec::new, |text| wrap(text, max_width));
        // What is deleted is more important if there is only room for one of them.
        let has_room = warning.len() + footer.len() + 3 + rows.len().min(3) <= max_height;
        let mut below: Vec<_> = warning
            .into_iter()
            .filter(|_| has_room)
            .map(|text| (text, error_style))
            .collect();
        below.extend(footer.into_iter().map(|text| (text, text_style)));

        // the borders, and an empty line above the footer
        let used = below.len() + 3;
        self.height = rows.len().min(max_height.saturating_sub(used)).max(1);
        self.scroll = self.scroll.min(rows.len() - self.height.min(rows.len()));

        let width_of = |text: &str| text.chars().map(|c| c.width().unwrap_or(0)).sum::<usize>();
        let width = rows
            .iter()
            .chain(&below)
            .map(|(text, _)| width_of(text))
            .max()
            .unwrap_or(0)
            .max(30)
            .min(max_width);
        let (width, height) = (width as u16 + 4, (self.height + used) as u16);
        let popup = Rect::new(
            area.x + area.width.saturating_sub(width) / 2,
            area.y + area.height.saturating_sub(height) / 2,
            width,
            height,
        )
        .intersection(area);
        surface.clear_with(popup, theme.get("ui.popup").patch(text_style));

        let count = self.lines.len();
        let mut title = format!(
            " Make {count} change{}? ",
            if count == 1 { "" } else { "s" }
        );
        if rows.len() > self.height {
            title = format!(
                "{title}({}-{} of {} lines, j/k to scroll) ",
                self.scroll + 1,
                self.scroll + self.height,
                rows.len()
            );
        }
        let block = Block::bordered().title(title);
        let inner = block.inner(popup).clip_left(1).clip_right(1);
        block.render(popup, surface);

        let shown = rows.iter().skip(self.scroll).take(self.height);
        for (index, (text, style)) in shown.enumerate() {
            let y = inner.y + index as u16;
            if y < inner.bottom() {
                surface.set_stringn(inner.x, y, text, inner.width as usize, *style);
            }
        }
        // the footer is at the bottom even if there is hardly any room
        for (index, (text, style)) in below.iter().rev().enumerate() {
            let y = (inner.bottom()).saturating_sub(1 + index as u16);
            if y >= inner.y && inner.height > 0 {
                surface.set_stringn(inner.x, y, text, inner.width as usize, *style);
            }
        }
    }

    fn id(&self) -> Option<&'static str> {
        Some(ID)
    }
}

#[cfg(test)]
mod test {
    use super::wrap;

    #[test]
    fn wraps_long_paths() {
        assert_eq!(wrap("abcdef", 4), ["abcd", "ef"]);
        assert_eq!(wrap("日本語", 4), ["日本", "語"]);
        assert_eq!(wrap("", 4), [""]);
        assert_eq!(wrap("ab", 1), ["a", "b"]);
    }
}
