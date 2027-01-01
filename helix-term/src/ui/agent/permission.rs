//! Asks whether the agent may use a tool. What it wants to do is in the conversation, so this is
//! only as large as it has to be.

use helix_core::unicode::width::UnicodeWidthStr;
use helix_view::graphics::Rect;
use serde_json::Value;
use tui::{
    buffer::Buffer as Surface,
    widgets::{Block, Widget as _},
};

use super::protocol::PermissionOption;
use crate::{
    compositor::{Component, Context, Event, EventResult},
    ctrl, key,
    ui::EditorView,
};

pub const ID: &str = "agent-permission";

pub struct Permission {
    /// The id of the agent's request.
    request: Value,
    options: Vec<PermissionOption>,
    /// Covers the message, so that the conversation stays visible.
    area: Rect,
}

impl Permission {
    pub fn new(request: Value, options: Vec<PermissionOption>, area: Rect) -> Self {
        Self {
            request,
            options,
            area,
        }
    }

    fn answer(&self, index: usize) -> EventResult {
        let Some(option) = self.options.get(index) else {
            return EventResult::Consumed(None);
        };
        let (request, option) = (self.request.clone(), option.option_id.clone());
        EventResult::Consumed(Some(Box::new(move |compositor, cx| {
            compositor.remove(ID);
            if let Some(view) = compositor.find::<EditorView>() {
                view.agent.answer(cx.editor, &request, &option);
            }
        })))
    }
}

impl Component for Permission {
    fn handle_event(&mut self, event: &Event, _cx: &mut Context) -> EventResult {
        match event {
            Event::Key(key) => match *key {
                key!(Esc) | key!('q') | ctrl!('c') => {
                    EventResult::Consumed(Some(Box::new(|compositor, _| {
                        compositor.remove(ID);
                    })))
                }
                // There is no default, so that nothing is allowed by accident.
                key => match key.char().and_then(|c| c.to_digit(10)) {
                    Some(digit @ 1..) if key.modifiers.is_empty() => {
                        self.answer(digit as usize - 1)
                    }
                    _ => EventResult::Consumed(None),
                },
            },
            Event::Mouse(_) | Event::Paste(_) => EventResult::Consumed(None),
            _ => EventResult::Ignored(None),
        }
    }

    fn render(&mut self, area: Rect, surface: &mut Surface, cx: &mut Context) {
        let style = cx.editor.theme.get("ui.text");
        let mut lines: Vec<_> = self
            .options
            .iter()
            .enumerate()
            .map(|(index, option)| format!("{}: {}", index + 1, option.name))
            .collect();
        lines.push("Esc: answer later".into());

        // 2 for the borders and 2 for the padding
        let width = lines.iter().map(|line| line.width()).max().unwrap_or(0) as u16 + 4;
        let width = width.max(self.area.width).min(area.width);
        let height = (lines.len() as u16 + 2).min(area.height);
        let bottom = self.area.bottom().clamp(height, area.bottom().max(height));
        let left = self.area.x.min(area.right().saturating_sub(width));
        let popup = Rect::new(left, bottom - height, width, height).intersection(area);
        surface.clear_with(popup, cx.editor.theme.get("ui.popup").patch(style));
        let block = Block::bordered().title(" Allow this? ");
        let inner = block.inner(popup).clip_left(1).clip_right(1);
        block.render(popup, surface);
        for (line, y) in lines.iter().zip(inner.top()..inner.bottom()) {
            surface.set_stringn(inner.x, y, line, inner.width as usize, style);
        }
    }

    fn id(&self) -> Option<&'static str> {
        Some(ID)
    }
}
