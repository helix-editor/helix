use crate::doc_formatter::{DocumentFormatter, TextFormat};
use crate::text_annotations::{Conceal, InlineAnnotation, Overlay, TextAnnotations};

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

fn conceal_text(
    text: &str,
    softwrap: bool,
    conceals: &[Conceal],
    skip_ranges: impl IntoIterator<Item = std::ops::Range<usize>>,
) -> String {
    DocumentFormatter::new_at_prev_checkpoint(
        text.into(),
        &TextFormat::new_test(softwrap),
        TextAnnotations::default().add_conceal(conceals, skip_ranges, None),
        0,
    )
    .collect_to_str()
}

#[test]
fn conceal() {
    assert_eq!(
        conceal_text(
            "hello world",
            false,
            &[Conceal::new(0, 5, "X")],
            std::iter::once(0..0)
        ),
        "X world "
    );
    assert_eq!(
        conceal_text(
            "hello world",
            false,
            &[Conceal::new(0, 5, "hi")],
            std::iter::once(0..0)
        ),
        "hi world "
    );
    // Multi-grapheme replacements keep the document character count.
    assert_eq!(
        conceal_text(
            "hello world",
            false,
            &[Conceal::new(0, 5, "abc")],
            std::iter::once(0..0)
        ),
        "abc world "
    );
    // Ranges covering a full multi-char grapheme are concealed as one unit.
    assert_eq!(
        conceal_text(
            "e\u{301}x",
            false,
            &[Conceal::new(0, 2, "E")],
            std::iter::once(0..0)
        ),
        "Ex "
    );
    // Conceal ranges that include a line break are ignored. Query ranges never
    // include line breaks, but a stale range can after an edit.
    assert_eq!(
        conceal_text(
            "foo\nbar",
            false,
            &[Conceal::new(0, 7, "X")],
            std::iter::once(0..0)
        ),
        "foo \nbar "
    );
    // An empty replacement hides the range and takes no visual columns.
    assert_eq!(
        conceal_text(
            "hello world",
            false,
            &[Conceal::new(0, 5, "")],
            std::iter::once(0..0)
        ),
        " world "
    );
    assert_eq!(
        conceal_text(
            "foo bar baz",
            true,
            &[Conceal::new(4, 7, "")],
            std::iter::once(0..0)
        ),
        "foo  baz "
    );
    // Empty conceal over a full multi-char grapheme hides it.
    assert_eq!(
        conceal_text(
            "e\u{301}x",
            false,
            &[Conceal::new(0, 2, "")],
            std::iter::once(0..0)
        ),
        "x "
    );
    // Ranges that start in a skip range are shown instead of concealed.
    assert_eq!(
        conceal_text(
            "hello world",
            false,
            &[Conceal::new(0, 5, "X")],
            std::iter::once(0..6)
        ),
        "hello world "
    );
    // A range that starts after the skip range is still concealed.
    assert_eq!(
        conceal_text(
            "hello world",
            false,
            &[Conceal::new(0, 5, "X"), Conceal::new(6, 11, "Y")],
            std::iter::once(0..6),
        ),
        "hello Y "
    );
    // Multiple skip ranges reveal only the selected lines.
    assert_eq!(
        conceal_text(
            "hello world",
            false,
            &[Conceal::new(0, 5, "X"), Conceal::new(6, 11, "Y")],
            [0..1, 6..7],
        ),
        "hello world "
    );
    // Softwrap uses the same grapheme stream.
    assert_eq!(
        conceal_text(
            "foo bar baz",
            true,
            &[Conceal::new(4, 7, "B")],
            std::iter::once(0..0)
        ),
        "foo B baz "
    );
    assert_eq!(
        conceal_text(
            "foo bar baz",
            true,
            &[Conceal::new(4, 7, "BC")],
            std::iter::once(0..0)
        ),
        "foo BC baz "
    );
    // Concealed characters still count for later annotation positions.
    let annotations = [InlineAnnotation::new(6, "!")];
    let conceals = [Conceal::new(0, 5, "X")];
    let formatted = DocumentFormatter::new_at_prev_checkpoint(
        "hello world".into(),
        &TextFormat::new_test(false),
        TextAnnotations::default()
            .add_inline_annotations(&annotations, None)
            .add_conceal(&conceals, std::iter::once(0..0), None),
        0,
    )
    .collect_to_str();
    assert_eq!(formatted, "X !world ");
    // Inline annotations inside concealed text are skipped.
    let annotations = [InlineAnnotation::new(2, "!")];
    let formatted = DocumentFormatter::new_at_prev_checkpoint(
        "hello world".into(),
        &TextFormat::new_test(false),
        TextAnnotations::default()
            .add_inline_annotations(&annotations, None)
            .add_conceal(&conceals, std::iter::once(0..0), None),
        0,
    )
    .collect_to_str();
    assert_eq!(formatted, "X world ");
    // Inline annotations after a hidden range move left with the text.
    let empty_conceals = [Conceal::new(0, 5, "")];
    let annotations = [InlineAnnotation::new(6, "!")];
    let formatted = DocumentFormatter::new_at_prev_checkpoint(
        "hello world".into(),
        &TextFormat::new_test(false),
        TextAnnotations::default()
            .add_inline_annotations(&annotations, None)
            .add_conceal(&empty_conceals, std::iter::once(0..0), None),
        0,
    )
    .collect_to_str();
    assert_eq!(formatted, " !world ");
}

#[test]
fn conceal_resets_at_checkpoint() {
    let text: crate::Rope = "abc\ndef".into();
    let conceals = [Conceal::new(0, 3, "A"), Conceal::new(4, 7, "B")];
    let mut annotations = TextAnnotations::default();
    annotations.add_conceal(&conceals, std::iter::once(0..0), None);
    let formatted = DocumentFormatter::new_at_prev_checkpoint(
        text.slice(..),
        &TextFormat::new_test(false),
        &annotations,
        4,
    )
    .collect_to_str();
    assert_eq!(formatted, "B ");
}

#[test]
fn conceal_ignores_misaligned_ranges() {
    // "e\u{301}" is one grapheme made of two characters. A stale range ending
    // inside the grapheme must be ignored instead of panicking.
    assert_eq!(
        conceal_text(
            "e\u{301}x",
            false,
            &[Conceal::new(0, 1, "X")],
            std::iter::once(0..0)
        ),
        "e\u{301}x "
    );
    // A stale range extending past the end of the document is ignored.
    assert_eq!(
        conceal_text(
            "abc",
            false,
            &[Conceal::new(1, 10, "X")],
            std::iter::once(0..0)
        ),
        "abc "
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
