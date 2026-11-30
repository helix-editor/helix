use crate::compositor::{Component, Context};
use helix_view::graphics::{Margin, Rect};
use helix_view::info::Info;
use tui::buffer::Buffer as Surface;
use tui::text::Text;
use tui::widgets::{Block, Paragraph, Widget};

fn info_area(viewport: Rect, width: u16, height: u16) -> Rect {
    // Keep the popup's border above the statusline when it cannot fit.
    let viewport = viewport.clip_bottom(2);
    viewport.intersection(Rect::new(
        viewport.width.saturating_sub(width),
        viewport.height.saturating_sub(height),
        width,
        height,
    ))
}

impl Component for Info {
    fn render(&mut self, viewport: Rect, surface: &mut Surface, cx: &mut Context) {
        let text_style = cx.editor.theme.get("ui.text.info");
        let popup_style = cx.editor.theme.get("ui.popup.info");

        // Calculate the area of the terminal to modify. Because we want to
        // render at the bottom right, we use the viewport's width and height
        // which evaluate to the most bottom right coordinate.
        let width = self.width + 2 + 2; // +2 for border, +2 for margin
        let height = self.height + 2; // +2 for border
        let area = info_area(viewport, width, height);
        surface.clear_with(area, popup_style);

        let block = Block::bordered()
            .title(self.title.as_ref())
            .border_style(popup_style);

        let margin = Margin::horizontal(1);
        let inner = block.inner(area).inner(margin);
        block.render(area, surface);

        Paragraph::new(&Text::from(self.text.as_str()))
            .style(text_style)
            .render(inner, surface);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_reserves_space_for_the_statusline_when_terminal_is_short() {
        let viewport = Rect::new(0, 0, 80, 12);
        let area = info_area(viewport, 30, 20);

        assert_eq!(area.bottom(), viewport.bottom() - 2);
    }
}
