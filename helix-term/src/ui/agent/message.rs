//! Turns what was typed into the content of a message. Files are mentioned like `@src/main.rs`, and
//! lines of them like `@src/main.rs#L3-7`.

use std::{
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

use helix_core::Rope;
use helix_stdx::Url;
use helix_view::Editor;
use serde_json::{json, Value};

/// The mention of a file or some of its lines, which start at 1.
pub fn mention(path: &Path, lines: Option<RangeInclusive<usize>>) -> String {
    let path = helix_stdx::path::get_relative_path(path);
    let path = path.display();
    match lines {
        Some(lines) if lines.start() == lines.end() => format!("@{path}#L{}", lines.start()),
        Some(lines) => format!("@{path}#L{}-{}", lines.start(), lines.end()),
        None => format!("@{path}"),
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Mention<'a> {
    path: &'a str,
    lines: Option<RangeInclusive<usize>>,
}

fn parse_lines(text: &str) -> Option<RangeInclusive<usize>> {
    let text = text.strip_prefix('L')?;
    let (start, end) = text.split_once('-').unwrap_or((text, text));
    let start = start.parse().ok()?;
    let end = end.trim_start_matches('L').parse().ok()?;
    (1..=end).contains(&start).then_some(start..=end)
}

/// Splits the text at words that start with an `@`.
fn words(text: &str) -> impl Iterator<Item = (&str, Option<Mention<'_>>)> {
    text.split_inclusive(char::is_whitespace).flat_map(|part| {
        let word = part.trim_end();
        let word = word.trim_end_matches(['.', ',', ';', ':', '!', '?', ')']);
        let mention = word.strip_prefix('@').filter(|path| !path.is_empty());
        let mention = mention.map(|mention| {
            let lines = mention
                .rsplit_once('#')
                .and_then(|(path, lines)| Some((path, parse_lines(lines)?)));
            match lines {
                Some((path, lines)) => Mention {
                    path,
                    lines: Some(lines),
                },
                None => Mention {
                    path: mention,
                    lines: None,
                },
            }
        });
        let end = if mention.is_some() { word.len() } else { 0 };
        [(&part[..end], mention), (&part[end..], None)]
    })
}

/// What a mention stands for. Returns `None` if there is no such file.
fn resolve(editor: &Editor, mention: &Mention) -> Option<Value> {
    let path: PathBuf = helix_stdx::path::canonicalize(mention.path);
    let doc = editor.document_by_path(&path);
    if doc.is_none() && !path.exists() {
        return None;
    }
    let mut uri = Url::from_file_path(&path).ok()?.to_string();
    // the agent only sees what was saved
    let unsaved = doc.filter(|doc| doc.is_modified());
    if mention.lines.is_none() && unsaved.is_none() {
        return Some(json!({ "type": "resource_link", "name": mention.path, "uri": uri }));
    }
    let text = match doc {
        Some(doc) => doc.text().clone(),
        None => Rope::from(std::fs::read_to_string(&path).ok()?),
    };
    let mut slice = text.slice(..);
    if let Some(lines) = &mention.lines {
        uri += &format!("#L{}-{}", lines.start(), lines.end());
        let start = text.try_line_to_char(lines.start() - 1).ok()?;
        let end = text.line_to_char((*lines.end()).min(text.len_lines()));
        slice = text.slice(start..end);
    }
    let resource = json!({ "uri": uri, "text": slice.to_string() });
    Some(json!({ "type": "resource", "resource": resource }))
}

/// The content of a message, with the files that are mentioned in it.
pub fn content(editor: &Editor, text: &str) -> Vec<Value> {
    let mut content = Vec::new();
    let mut plain = String::new();
    for (word, mention) in words(text) {
        match mention.and_then(|mention| resolve(editor, &mention)) {
            Some(block) => {
                if !plain.is_empty() {
                    content.push(json!({ "type": "text", "text": std::mem::take(&mut plain) }));
                }
                content.push(block);
            }
            None => plain.push_str(word),
        }
    }
    if !plain.trim().is_empty() {
        content.push(json!({ "type": "text", "text": plain }));
    }
    content
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn finds_mentions() {
        let mentions = |text| -> Vec<_> {
            // nothing gets lost
            let all: String = words(text).map(|(word, _)| word).collect();
            assert_eq!(all, text);
            let mentions = words(text).filter_map(|(_, mention)| mention);
            mentions
                .map(|mention| (mention.path, mention.lines))
                .collect()
        };
        assert_eq!(mentions("a me@example.com @ b\n"), []);
        assert_eq!(
            mentions("see @a/b.rs, and\n@c#L3-7."),
            [("a/b.rs", None), ("c", Some(3..=7))]
        );
        assert_eq!(
            mentions("@a#L3 @b#L3-L4 @c#L0 @d#L5-4 @e#f"),
            [
                ("a", Some(3..=3)),
                ("b", Some(3..=4)),
                ("c#L0", None),
                ("d#L5-4", None),
                ("e#f", None)
            ]
        );
    }

    #[test]
    fn makes_mentions() {
        let path = Path::new("/a/b");
        assert_eq!(mention(path, None), "@/a/b");
        assert_eq!(mention(path, Some(3..=3)), "@/a/b#L3");
        assert_eq!(mention(path, Some(3..=4)), "@/a/b#L3-4");
    }
}
