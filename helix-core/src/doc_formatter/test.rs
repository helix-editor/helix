use crate::doc_formatter::{DocumentFormatter, TextFormat};
use crate::text_annotations::{InlineAnnotation, Overlay, TextAnnotations};

impl TextFormat {
    fn new_test(softwrap: bool) -> Self {
        TextFormat {
            soft_wrap: softwrap,
            tab_width: 2,
            max_wrap: 3,
            max_indent_retain: 4,
            wrap_indicator: ".".into(),
            wrap_indicator_highlight: None,
            // use a prime number to allow lining up too often with repeat
            viewport_width: 17,
            soft_wrap_at_text_width: false,
        }
    }
}

impl<'t> DocumentFormatter<'t> {
    fn collect_to_str(&mut self) -> String {
        use std::fmt::Write;
        let mut res = String::new();
        let viewport_width = self.text_fmt.viewport_width;
        let soft_wrap_at_text_width = self.text_fmt.soft_wrap_at_text_width;
        let mut line = 0;

        for grapheme in self {
            if grapheme.visual_pos.row != line {
                line += 1;
                assert_eq!(grapheme.visual_pos.row, line);
                write!(res, "\n{}", ".".repeat(grapheme.visual_pos.col)).unwrap();
            }
            if !soft_wrap_at_text_width {
                assert!(
                    grapheme.visual_pos.col <= viewport_width as usize,
                    "softwrapped failed {}<={viewport_width}",
                    grapheme.visual_pos.col
                );
            }
            write!(res, "{}", grapheme.raw).unwrap();
        }

        res
    }
}

fn softwrap_text(text: &str) -> String {
    DocumentFormatter::new_at_prev_checkpoint(
        text.into(),
        &TextFormat::new_test(true),
        &TextAnnotations::default(),
        0,
    )
    .collect_to_str()
}

#[test]
fn basic_softwrap() {
    assert_eq!(
        softwrap_text(&"foo ".repeat(10)),
        "foo foo foo foo \n.foo foo foo foo \n.foo foo  "
    );
    assert_eq!(
        softwrap_text(&"fooo ".repeat(10)),
        "fooo fooo fooo \n.fooo fooo fooo \n.fooo fooo fooo \n.fooo  "
    );

    // check that we don't wrap unnecessarily
    assert_eq!(softwrap_text("\t\txxxx1xxxx2xx\n"), "    xxxx1xxxx2xx \n ");
}

#[test]
fn softwrap_indentation() {
    assert_eq!(
        softwrap_text("\t\tfoo1 foo2 foo3 foo4 foo5 foo6\n"),
        "    foo1 foo2 \n.....foo3 foo4 \n.....foo5 foo6 \n "
    );
    assert_eq!(
        softwrap_text("\t\t\tfoo1 foo2 foo3 foo4 foo5 foo6\n"),
        "      foo1 foo2 \n.foo3 foo4 foo5 \n.foo6 \n "
    );
}

#[test]
fn long_word_softwrap() {
    assert_eq!(
        softwrap_text("\t\txxxx1xxxx2xxxx3xxxx4xxxx5xxxx6xxxx7xxxx8xxxx9xxx\n"),
        "    xxxx1xxxx2xxx\n.....x3xxxx4xxxx5\n.....xxxx6xxxx7xx\n.....xx8xxxx9xxx \n "
    );
    assert_eq!(
        softwrap_text("xxxxxxxx1xxxx2xxx\n"),
        "xxxxxxxx1xxxx2xxx\n. \n "
    );
    assert_eq!(
        softwrap_text("\t\txxxx1xxxx 2xxxx3xxxx4xxxx5xxxx6xxxx7xxxx8xxxx9xxx\n"),
        "    xxxx1xxxx \n.....2xxxx3xxxx4x\n.....xxx5xxxx6xxx\n.....x7xxxx8xxxx9\n.....xxx \n "
    );
    assert_eq!(
        softwrap_text("\t\txxxx1xxx 2xxxx3xxxx4xxxx5xxxx6xxxx7xxxx8xxxx9xxx\n"),
        "    xxxx1xxx 2xxx\n.....x3xxxx4xxxx5\n.....xxxx6xxxx7xx\n.....xx8xxxx9xxx \n "
    );
}

#[test]
fn softwrap_multichar_grapheme() {
    assert_eq!(
        softwrap_text("xxxx xxxx xxx a\u{0301}bc\n"),
        "xxxx xxxx xxx \n.ábc \n "
    )
}

fn softwrap_text_at_text_width(text: &str) -> String {
    let mut text_fmt = TextFormat::new_test(true);
    text_fmt.soft_wrap_at_text_width = true;
    let annotations = TextAnnotations::default();
    let mut formatter =
        DocumentFormatter::new_at_prev_checkpoint(text.into(), &text_fmt, &annotations, 0);
    formatter.collect_to_str()
}
#[test]
fn long_word_softwrap_text_width() {
    assert_eq!(
        softwrap_text_at_text_width("xxxxxxxx1xxxx2xxx\nxxxxxxxx1xxxx2xxx"),
        "xxxxxxxx1xxxx2xxx \nxxxxxxxx1xxxx2xxx "
    );
}

fn overlay_text(text: &str, char_pos: usize, softwrap: bool, overlays: &[Overlay]) -> String {
    DocumentFormatter::new_at_prev_checkpoint(
        text.into(),
        &TextFormat::new_test(softwrap),
        TextAnnotations::default().add_overlay(overlays, None),
        char_pos,
    )
    .collect_to_str()
}

#[test]
fn overlay() {
    assert_eq!(
        overlay_text(
            "foobar",
            0,
            false,
            &[Overlay::new(0, "X"), Overlay::new(2, "\t")],
        ),
        "Xo  bar "
    );
    assert_eq!(
        overlay_text(
            &"foo ".repeat(10),
            0,
            true,
            &[
                Overlay::new(2, "\t"),
                Overlay::new(5, "\t"),
                Overlay::new(16, "X"),
            ]
        ),
        "fo   f  o foo \n.foo Xoo foo foo \n.foo foo foo  "
    );
}

fn annotate_text(text: &str, softwrap: bool, annotations: &[InlineAnnotation]) -> String {
    DocumentFormatter::new_at_prev_checkpoint(
        text.into(),
        &TextFormat::new_test(softwrap),
        TextAnnotations::default().add_inline_annotations(annotations, None),
        0,
    )
    .collect_to_str()
}

#[test]
fn annotation() {
    assert_eq!(
        annotate_text("bar", false, &[InlineAnnotation::new(0, "foo")]),
        "foobar "
    );
    assert_eq!(
        annotate_text(
            &"foo ".repeat(10),
            true,
            &[InlineAnnotation::new(0, "foo ")]
        ),
        "foo foo foo foo \n.foo foo foo foo \n.foo foo foo  "
    );
}

#[test]
fn annotation_and_overlay() {
    let annotations = [InlineAnnotation {
        char_idx: 0,
        text: "fooo".into(),
    }];
    let overlay = [Overlay {
        char_idx: 0,
        grapheme: "\t".into(),
    }];
    assert_eq!(
        DocumentFormatter::new_at_prev_checkpoint(
            "bbar".into(),
            &TextFormat::new_test(false),
            TextAnnotations::default()
                .add_inline_annotations(annotations.as_slice(), None)
                .add_overlay(overlay.as_slice(), None),
            0,
        )
        .collect_to_str(),
        "fooo  bar "
    );
}

#[test]
fn soft_wrapped_long_line_starts_near_anchor() {
    let rope = crate::Rope::from(format!("first\n{}end", "a".repeat(65536)));
    let anchor = rope.len_chars() - 1;
    let annotations = TextAnnotations::default();
    let wrapped = TextFormat::new_test(true);
    let plain = TextFormat::new_test(false);
    let checkpoint = |fmt| {
        DocumentFormatter::new_at_prev_checkpoint(rope.slice(..), fmt, &annotations, anchor)
            .next_char_pos()
    };
    assert_eq!(checkpoint(&plain), 6);
    let start = checkpoint(&wrapped);
    assert!(
        start <= anchor && anchor - start <= 4096,
        "started at {start} for anchor {anchor}"
    );
}

#[test]
fn long_line_checkpoint_matches_sequential_rendering() {
    let text = crate::Rope::from(format!(
        "hdr\r\n{}e\u{301}\t界{}x\r\nend",
        "a".repeat(4095),
        "b".repeat(4096)
    ));
    let text = text.slice(..);
    let split = 5 + 4097;
    let inline = [InlineAnnotation::new(split, "hint")];
    let mut annotations = TextAnnotations::default();
    annotations.add_inline_annotations(&inline, None);
    for indicator in ["", "↪ "] {
        let mut fmt = TextFormat::new_test(true);
        fmt.wrap_indicator = indicator.into();
        let render = |anchor| {
            DocumentFormatter::new_at_prev_checkpoint(text, &fmt, &annotations, anchor)
                .map(|g| {
                    (
                        g.char_idx,
                        g.line_idx,
                        g.visual_pos,
                        g.is_virtual(),
                        g.width(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let all = render(0);
        for (anchor, start) in [
            (split - 1, 5),
            (split, split),
            (split + 1, split),
            (5 + 8192, 5 + 8192),
        ] {
            let mut expected: Vec<_> = all.iter().copied().filter(|g| g.0 >= start).collect();
            let row = expected[0].2.row;
            for g in &mut expected {
                g.2.row -= row;
            }
            let actual = render(anchor);
            assert_eq!(actual.len(), expected.len());
            for (a, b) in actual.iter().zip(&expected) {
                assert_eq!(a, b);
            }
        }
    }
}

#[test]
fn long_line_checkpoint_vertical_navigation() {
    let rope = crate::Rope::from("a".repeat(8200));
    let text = rope.slice(..);
    let annotations = TextAnnotations::default();
    let fmt = TextFormat::new_test(true);
    let at = |anchor, offset| {
        crate::char_idx_at_visual_offset(text, anchor, offset, 1, &fmt, &annotations)
    };
    for pos in [4096, 8192] {
        let (prev, _) = at(pos, -1);
        assert!(prev < pos);
        assert_eq!(at(prev, 1), (pos, 0));
        assert_eq!(at(pos, 0), (pos, 0));
    }
}

#[test]
fn long_line_checkpoint_edge_cases() {
    for ending in ["", "\n", "\r\n"] {
        for len in [4095, 4096, 4097, 8192] {
            let rope = crate::Rope::from(format!("{}{}", "x".repeat(len), ending));
            let text = rope.slice(..);
            let fmt = TextFormat::new_test(true);
            let annotations = TextAnnotations::default();
            let checkpoint = |idx| {
                DocumentFormatter::new_at_prev_checkpoint(text, &fmt, &annotations, idx)
                    .next_char_pos()
            };
            assert_eq!(checkpoint(len), ((len - 1) / 4096) * 4096);
            let all = DocumentFormatter::new_at_prev_checkpoint(text, &fmt, &annotations, 0);
            let mut count = 0;
            for g in all {
                assert_eq!(g.char_idx, count);
                count += g.doc_chars();
            }
            assert_eq!(count, text.len_chars());
        }
    }
    let rope = crate::Rope::from(format!("a{}b", "\u{301}".repeat(9000)));
    let text = rope.slice(..);
    let fmt = TextFormat::new_test(true);
    let annotations = TextAnnotations::default();
    let checkpoint = |idx| {
        DocumentFormatter::new_at_prev_checkpoint(text, &fmt, &annotations, idx).next_char_pos()
    };
    assert_eq!(checkpoint(8192), 0);
    assert_eq!(checkpoint(9001), 9001);
}

#[test]
fn wide_grapheme_before_checkpoint_fits_viewport() {
    let rope = crate::Rope::from(format!("{}界b", "a".repeat(4095)));
    let mut fmt = TextFormat::new_test(true);
    fmt.viewport_width = 16;
    let annotations = TextAnnotations::default();
    for g in DocumentFormatter::new_at_prev_checkpoint(rope.slice(..), &fmt, &annotations, 0) {
        assert!(g.visual_pos.col + g.width() <= 16, "{g:?}");
    }
}
