//! The conversation as Markdown, which the document in the pane is updated from.

use std::fmt::Write;

use helix_core::{diff::display_diff, Change, Tendril};
use helix_view::{graphics::Style, Theme};
use serde_json::Value;

use super::protocol::{
    ContentBlock, Location, PlanEntry, PlanStatus, ToolCall, ToolContent, ToolKind, ToolStatus,
};

/// How many lines of the output of a program are shown.
const MAX_OUTPUT_LINES: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolState {
    Running,
    /// The user has to allow it.
    Waiting,
    Completed,
    Failed,
    Stopped,
}

#[derive(Debug)]
struct Tool {
    id: String,
    title: String,
    kind: ToolKind,
    state: ToolState,
    content: Vec<ToolContent>,
    locations: Vec<Location>,
    input: Value,
}

#[derive(Debug)]
enum Content {
    User(String),
    Message { id: Option<String>, text: String },
    Thought { id: Option<String>, text: String },
    Tool(Tool),
    Plan(Vec<PlanEntry>),
    Notice(String),
    Error(String),
}

#[derive(Debug)]
struct Entry {
    content: Content,
    /// What the document has of it.
    shown: String,
    shown_chars: usize,
    is_changed: bool,
}

#[derive(Debug, Default)]
pub struct Transcript {
    entries: Vec<Entry>,
}

/// Makes characters visible that could hide or reorder text, or confuse the line numbers.
fn clean(text: &str) -> String {
    let is_hidden = |c: char| {
        let is_bidi = matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        is_bidi || c.is_control() && c != '\n' && c != '\t'
    };
    text.replace("\r\n", "\n").replace(is_hidden, "\u{fffd}")
}

fn code_block(language: &str, text: &str) -> String {
    // the fence has to be longer than the ones in the text
    let runs = text.split(|c| c != '`').map(str::len);
    let fence = "`".repeat(runs.max().unwrap_or(0).max(2) + 1);
    let text = text.strip_suffix('\n').unwrap_or(text);
    format!("{fence}{language}\n{text}\n{fence}\n")
}

/// The language and the text if all of this is a single code block.
fn parse_code_block(text: &str) -> Option<(&str, &str)> {
    let (first, rest) = text.trim().split_once('\n')?;
    let language = first.trim_start_matches('`');
    let fence = &first[..first.len() - language.len()];
    let body = rest.strip_suffix(fence)?;
    let is_block = fence.len() >= 3 && (body.is_empty() || body.ends_with('\n'));
    is_block.then_some((language, body))
}

/// The end of the text if it's long.
fn shorten(text: &str) -> String {
    let skipped = text.lines().count().saturating_sub(MAX_OUTPUT_LINES);
    if skipped == 0 {
        return text.into();
    }
    let rest: Vec<_> = text.lines().skip(skipped).collect();
    format!("[{skipped} more lines]\n{}", rest.join("\n"))
}

impl Tool {
    fn new(id: String) -> Self {
        Self {
            id,
            title: String::new(),
            kind: ToolKind::Other,
            state: ToolState::Running,
            content: Vec::new(),
            locations: Vec::new(),
            input: Value::Null,
        }
    }

    fn update(&mut self, update: ToolCall) {
        self.title = update.title.unwrap_or(std::mem::take(&mut self.title));
        self.kind = update.kind.unwrap_or(self.kind);
        self.locations = update
            .locations
            .unwrap_or(std::mem::take(&mut self.locations));
        self.input = update.raw_input.unwrap_or(self.input.take());
        self.content = update.content.unwrap_or(std::mem::take(&mut self.content));
        self.state = match update.status {
            Some(ToolStatus::Completed) => ToolState::Completed,
            Some(ToolStatus::Failed) => ToolState::Failed,
            Some(ToolStatus::Unfinished) if self.state != ToolState::Waiting => ToolState::Running,
            _ => self.state,
        };
    }

    fn render(&self) -> String {
        let mark = match self.state {
            ToolState::Running => "…",
            ToolState::Waiting => "?",
            ToolState::Completed => "✓",
            ToolState::Failed => "✗",
            ToolState::Stopped => "-",
        };
        let is_waiting = self.state == ToolState::Waiting;
        let mut text = format!("{mark} {}\n", self.title.trim());
        if is_waiting {
            self.render_input(&mut text);
        }
        let shows_text =
            is_waiting || self.state == ToolState::Failed || self.kind == ToolKind::Execute;
        for content in &self.content {
            match content {
                ToolContent::Diff {
                    path,
                    old_text,
                    new_text,
                } => {
                    let path = helix_stdx::path::get_relative_path(path.as_path());
                    if !self.title.contains(&*path.to_string_lossy()) {
                        let _ = writeln!(text, "{}", path.display());
                    }
                    let diff = display_diff(old_text.as_deref().unwrap_or_default(), new_text);
                    text.push_str(&code_block("diff", &diff));
                }
                ToolContent::Content { content } if shows_text => {
                    let content = content.clone().into_text();
                    let content = content.trim();
                    // everything has to be visible before it's allowed
                    let shorten = |text| {
                        if is_waiting {
                            String::from(text)
                        } else {
                            shorten(text)
                        }
                    };
                    if let Some((language, body)) = parse_code_block(content) {
                        text.push_str(&code_block(language, &shorten(body)));
                    } else if !content.is_empty() {
                        text.push_str(&shorten(content));
                        text.push('\n');
                    }
                }
                _ => (),
            }
        }
        if is_waiting {
            text.push_str("Enter in normal mode answers.\n");
        }
        text
    }

    /// Shows what the tool would be called with, unless the title or a diff has it all.
    fn render_input(&self, text: &mut String) {
        if let Some(command) = self.input.get("command").and_then(Value::as_str) {
            if command.trim() != self.title.trim() {
                text.push_str(&code_block("sh", command));
            }
            return;
        }
        let is_diff = |content: &ToolContent| matches!(content, ToolContent::Diff { .. });
        if self.content.iter().any(is_diff) || self.input.is_null() {
            return;
        }
        if let Ok(input) = serde_json::to_string_pretty(&self.input) {
            text.push_str(&code_block("json", &input));
        }
    }
}

impl Content {
    fn render(&self) -> String {
        let text = match self {
            Self::User(text) => {
                let lines = text.trim().lines();
                lines.fold(String::new(), |all, line| all + "> " + line + "\n")
            }
            Self::Message { text, .. } | Self::Thought { text, .. } => match text.trim() {
                "" => String::new(),
                text => format!("{text}\n"),
            },
            Self::Tool(tool) => tool.render(),
            Self::Plan(entries) => entries.iter().fold(String::new(), |all, entry| {
                let mark = match entry.status {
                    PlanStatus::Completed => "✓",
                    PlanStatus::InProgress => "…",
                    PlanStatus::Pending => " ",
                };
                all + "- [" + mark + "] " + entry.content.trim() + "\n"
            }),
            Self::Notice(text) | Self::Error(text) => format!("{}\n", text.trim()),
        };
        clean(&text)
    }

    /// The theme's scope for the whole entry.
    fn scope(&self) -> Option<&'static str> {
        match self {
            Self::Thought { .. } | Self::Notice(_) => Some("comment"),
            Self::Error(_) => Some("error"),
            _ => None,
        }
    }
}

impl Transcript {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn push(&mut self, content: Content) {
        self.entries.push(Entry {
            content,
            shown: String::new(),
            shown_chars: 0,
            is_changed: true,
        });
    }

    pub fn push_user(&mut self, text: String) {
        self.push(Content::User(text));
    }

    pub fn push_notice(&mut self, text: impl Into<String>) {
        self.push(Content::Notice(text.into()));
    }

    pub fn push_error(&mut self, text: impl Into<String>) {
        self.push(Content::Error(text.into()));
    }

    /// Adds to the last message, or starts a new one.
    pub fn push_message(&mut self, chunk: ContentBlock, message: Option<String>) {
        let chunk = chunk.into_text();
        if let Some(entry) = self.entries.last_mut() {
            if let Content::Message { id, text } = &mut entry.content {
                if *id == message {
                    text.push_str(&chunk);
                    entry.is_changed = true;
                    return;
                }
            }
        }
        self.push(Content::Message {
            id: message,
            text: chunk,
        });
    }

    /// Adds to the last thought, or starts a new one.
    pub fn push_thought(&mut self, chunk: ContentBlock, message: Option<String>) {
        let chunk = chunk.into_text();
        if let Some(entry) = self.entries.last_mut() {
            if let Content::Thought { id, text } = &mut entry.content {
                if *id == message {
                    text.push_str(&chunk);
                    entry.is_changed = true;
                    return;
                }
            }
        }
        self.push(Content::Thought {
            id: message,
            text: chunk,
        });
    }

    fn tool(&mut self, tool_id: &str) -> Option<(&mut Tool, &mut bool)> {
        self.entries
            .iter_mut()
            .rev()
            .find_map(|entry| match &mut entry.content {
                Content::Tool(tool) if tool.id == tool_id => Some((tool, &mut entry.is_changed)),
                _ => None,
            })
    }

    /// Returns whether the tool has just ended and can have changed files.
    pub fn update_tool(&mut self, update: ToolCall) -> bool {
        if self.tool(&update.tool_call_id).is_none() {
            self.push(Content::Tool(Tool::new(update.tool_call_id.clone())));
        }
        let (tool, is_changed) = self.tool(&update.tool_call_id).unwrap();
        let is_end = matches!(
            update.status,
            Some(ToolStatus::Completed | ToolStatus::Failed)
        );
        tool.update(update);
        *is_changed = true;
        let only_reads = matches!(
            tool.kind,
            ToolKind::Read | ToolKind::Search | ToolKind::Think | ToolKind::Fetch
        );
        is_end && !only_reads
    }

    /// Sets whether the user has to allow a tool call.
    pub fn set_waiting(&mut self, tool_id: &str, is_waiting: bool) {
        if let Some((tool, is_changed)) = self.tool(tool_id) {
            tool.state = match (is_waiting, tool.state) {
                (true, _) => ToolState::Waiting,
                (false, ToolState::Waiting) => ToolState::Running,
                (false, state) => state,
            };
            *is_changed = true;
        }
    }

    /// Updates the plan of the current turn.
    pub fn set_plan(&mut self, plan: Vec<PlanEntry>) {
        let turn = self
            .entries
            .iter_mut()
            .rev()
            .take_while(|entry| !matches!(entry.content, Content::User(_)));
        for entry in turn {
            if let Content::Plan(old) = &mut entry.content {
                *old = plan;
                entry.is_changed = true;
                return;
            }
        }
        if !plan.is_empty() {
            self.push(Content::Plan(plan));
        }
    }

    /// Nothing goes on after the end of a turn.
    pub fn end_turn(&mut self) {
        for entry in &mut self.entries {
            if let Content::Tool(tool) = &mut entry.content {
                if matches!(tool.state, ToolState::Running | ToolState::Waiting) {
                    tool.state = ToolState::Stopped;
                    entry.is_changed = true;
                }
            }
        }
    }

    /// Has to be called when the document is a new one.
    pub fn forget_shown(&mut self) {
        for entry in &mut self.entries {
            entry.shown.clear();
            entry.shown_chars = 0;
            entry.is_changed = true;
        }
    }

    pub fn is_changed(&self) -> bool {
        self.entries.iter().any(|entry| entry.is_changed)
    }

    /// Whether an entry is the same message as the one before it.
    fn is_repeated(&self, index: usize) -> bool {
        let text = |index: usize| match &self.entries[index].content {
            Content::Message { text, .. } => Some(text.trim()),
            _ => None,
        };
        text(index).is_some_and(|message| text(index - 1) == Some(message))
    }

    /// The edits that bring the document up to date. It starts with a single line break, which
    /// stays at its end.
    pub fn take_changes(&mut self) -> Vec<Change> {
        let mut changes = Vec::new();
        let mut start = 0;
        let mut previous = None;
        // some agents send the same message twice
        let is_repeated: Vec<_> = (0..self.entries.len())
            .map(|index| index > 0 && self.is_repeated(index))
            .collect();
        for (entry, is_repeated) in self.entries.iter_mut().zip(is_repeated) {
            let is_tool = matches!(entry.content, Content::Tool(_));
            let old_chars = entry.shown_chars;
            if std::mem::take(&mut entry.is_changed) {
                let mut text = if is_repeated {
                    String::new()
                } else {
                    entry.content.render()
                };
                // the kind of an entry never changes, so this only depends on the entry
                let is_list = is_tool && previous == Some(true);
                if previous.is_some() && !is_list && !text.is_empty() {
                    text.insert(0, '\n');
                }
                changes.extend(change(&entry.shown, &text, start));
                entry.shown_chars = text.chars().count();
                entry.shown = text;
            }
            start += old_chars;
            previous = Some(is_tool);
        }
        changes
    }

    /// The styles of the text that is shown, each with the char index that it starts at.
    pub fn styles(&self, theme: &Theme) -> Vec<(usize, Style)> {
        let mut styles = Vec::new();
        let mut start = 0;
        for entry in &self.entries {
            let end = start + entry.shown_chars;
            if let Some(scope) = entry.content.scope() {
                styles.push((start, theme.get(scope)));
                styles.push((end, Style::default()));
            }
            start = end;
        }
        styles
    }

    /// The char index that a tool call starts at in the document.
    pub fn tool_start(&self, tool_id: &str) -> Option<usize> {
        let mut start = 0;
        for entry in &self.entries {
            if matches!(&entry.content, Content::Tool(tool) if tool.id == tool_id) {
                return Some(start + usize::from(entry.shown.starts_with('\n')));
            }
            start += entry.shown_chars;
        }
        None
    }

    /// The first file that the tool call at this char index in the document is about.
    pub fn location_at(&self, index: usize) -> Option<&Location> {
        let mut end = 0;
        let entry = self.entries.iter().find(|entry| {
            end += entry.shown_chars;
            index < end
        })?;
        match &entry.content {
            Content::Tool(tool) => tool.locations.first(),
            _ => None,
        }
    }
}

/// The edit that turns `old` into `new`, without what they have in common at the start and end.
fn change(old: &str, new: &str, offset: usize) -> Option<Change> {
    if old == new {
        return None;
    }
    let prefix: usize = old
        .chars()
        .zip(new.chars())
        .take_while(|(old, new)| old == new)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let start = offset + old[..prefix].chars().count();
    let (old, new) = (&old[prefix..], &new[prefix..]);
    let suffix: usize = old
        .chars()
        .rev()
        .zip(new.chars().rev())
        .take_while(|(old, new)| old == new)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let end = start + old[..old.len() - suffix].chars().count();
    let text = &new[..new.len() - suffix];
    let text = (!text.is_empty()).then(|| Tendril::from(text));
    Some((start, end, text))
}

#[cfg(test)]
mod test {
    use helix_core::{Rope, Transaction};
    use serde_json::json;

    use super::*;

    fn text(text: &str) -> ContentBlock {
        ContentBlock::Text { text: text.into() }
    }

    fn tool(value: Value) -> ToolCall {
        serde_json::from_value(value).unwrap()
    }

    struct Shown(Rope);

    impl Shown {
        /// Applies the changes and compares the result.
        #[track_caller]
        fn expect(&mut self, transcript: &mut Transcript, expected: &str) {
            let changes = transcript.take_changes();
            Transaction::change(&self.0, changes.into_iter()).apply(&mut self.0);
            assert_eq!(self.0.to_string(), format!("{expected}\n"));
            assert!(!transcript.is_changed());
        }
    }

    #[test]
    fn conversation() {
        let mut transcript = Transcript::default();
        let mut shown = Shown("\n".into());
        shown.expect(&mut transcript, "");
        transcript.push_user("one\ntwo\n".into());
        shown.expect(&mut transcript, "> one\n> two\n");
        transcript.push_thought(text("hm"), None);
        transcript.push_message(text("\n\n"), Some("1".into()));
        shown.expect(&mut transcript, "> one\n> two\n\nhm\n");
        transcript.push_message(text("Hä"), Some("1".into()));
        transcript.push_message(text("llo\u{1b}\r\n"), Some("1".into()));
        transcript.push_message(text("again"), Some("2".into()));
        shown.expect(&mut transcript, "> one\n> two\n\nhm\n\nHällo�\n\nagain\n");

        // entries in the middle can change
        transcript.update_tool(tool(
            json!({"toolCallId": "a", "title": "Read a", "kind": "read"}),
        ));
        transcript.update_tool(tool(
            json!({"toolCallId": "b", "title": "Edit b", "kind": "edit"}),
        ));
        transcript.push_message(text("end"), None);
        shown.expect(
            &mut transcript,
            "> one\n> two\n\nhm\n\nHällo�\n\nagain\n\n… Read a\n… Edit b\n\nend\n",
        );
        assert!(!transcript.update_tool(tool(json!({"toolCallId": "a", "status": "completed"}))));
        let diff = json!([{"type": "diff", "path": "b", "oldText": "x\n", "newText": "y\n"}]);
        assert!(transcript.update_tool(tool(
            json!({"toolCallId": "b", "status": "completed", "content": diff,
                "locations": [{"path": "/b", "line": 3}]})
        )));
        let all = "> one\n> two\n\nhm\n\nHällo�\n\nagain\n\n✓ Read a\n✓ Edit b\n```diff\n-x\n+y\n```\n\nend\n";
        shown.expect(&mut transcript, all);

        let start = transcript.tool_start("b").unwrap();
        assert!(shown.0.slice(start..).to_string().starts_with("✓ Edit b"));
        let location = transcript.location_at(start).unwrap();
        assert_eq!(
            (location.path.to_str(), location.line),
            (Some("/b"), Some(3))
        );
        assert_eq!(transcript.location_at(start - 2), None);
        assert_eq!(transcript.location_at(10_000), None);

        // a new document gets everything
        transcript.forget_shown();
        Shown("\n".into()).expect(&mut transcript, all);
    }

    #[test]
    fn permissions_show_everything() {
        let mut transcript = Transcript::default();
        let mut shown = Shown("\n".into());
        transcript.update_tool(tool(
            json!({"toolCallId": "a", "title": "Long command", "kind": "execute",
                "status": "pending", "rawInput": {"command": "a\nb"}}),
        ));
        transcript.set_waiting("a", true);
        shown.expect(
            &mut transcript,
            "? Long command\n```sh\na\nb\n```\nEnter in normal mode answers.\n",
        );
        transcript.set_waiting("a", false);
        shown.expect(&mut transcript, "… Long command\n");
        transcript.end_turn();
        shown.expect(&mut transcript, "- Long command\n");

        let mut transcript = Transcript::default();
        transcript.update_tool(tool(
            json!({"toolCallId": "a", "title": "Other", "rawInput": {"x": 1}}),
        ));
        transcript.set_waiting("a", true);
        Shown("\n".into()).expect(
            &mut transcript,
            "? Other\n```json\n{\n  \"x\": 1\n}\n```\nEnter in normal mode answers.\n",
        );
    }

    #[test]
    fn plans() {
        let plan = |status: &str| {
            serde_json::from_value(json!([{"content": "a", "priority": "high", "status": status}]))
                .unwrap()
        };
        let mut transcript = Transcript::default();
        let mut shown = Shown("\n".into());
        transcript.set_plan(plan("pending"));
        transcript.push_notice("n");
        transcript.set_plan(plan("in_progress"));
        shown.expect(&mut transcript, "- […] a\n\nn\n");
        transcript.push_user("next".into());
        transcript.set_plan(plan("completed"));
        shown.expect(&mut transcript, "- […] a\n\nn\n\n> next\n\n- [✓] a\n");
    }

    #[test]
    fn code_blocks() {
        assert_eq!(code_block("a", "b"), "```a\nb\n```\n");
        assert_eq!(code_block("", "```\nb\n```\n"), "````\n```\nb\n```\n````\n");
        assert_eq!(parse_code_block("```sh\na\nb\n```"), Some(("sh", "a\nb\n")));
        assert_eq!(parse_code_block("```\n```\n"), Some(("", "")));
        for text in ["", "a", "a\nb", "```sh\na", "``\na\n``"] {
            assert_eq!(parse_code_block(text), None, "{text}");
        }
        let long: String = (0..30).map(|line| format!("{line}\n")).collect();
        let short = shorten(&long);
        assert!(short.starts_with("[10 more lines]\n10\n") && short.ends_with("\n29"));
        assert_eq!(shorten("a\n"), "a\n");
    }
}
