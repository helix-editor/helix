//! Vertical movement and visual coordinates around inline annotations.

use helix_core::{
    doc_formatter::TextFormat,
    movement::{move_vertically_visual, Direction, Movement},
    text_annotations::{InlineAnnotation, TextAnnotations},
    Range, Rope,
};

fn wrapped(width: u16) -> TextFormat {
    TextFormat {
        soft_wrap: true,
        viewport_width: width,
        max_indent_retain: 0,
        wrap_indicator: "".into(),
        ..TextFormat::default()
    }
}

#[test]
fn visual_down_skips_hint_after_multichar_grapheme() {
    let text = Rope::from("e\u{301}x\n");
    let hints = [InlineAnnotation::new(2, "hint hint hint hint ")];
    let mut annotations = TextAnnotations::default();
    annotations.add_inline_annotations(&hints, None);
    let result = move_vertically_visual(
        text.slice(..),
        Range::new(0, 2),
        Direction::Forward,
        1,
        Movement::Move,
        &wrapped(8),
        &mut annotations,
    );
    assert_eq!(result.cursor(text.slice(..)), 2);
}
