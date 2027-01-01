//! Completes commands like `/compact`, settings like `/mode plan` and files like `@src/main.rs` in
//! the message.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use helix_core::{self as core, completion::CompletionProvider, RopeSlice};
use helix_event::TaskHandle;
use helix_view::{
    document::SavePoint, editor::FilePickerConfig, handlers::completion::ResponseContext, Editor,
};
use nucleo::{
    pattern::{Atom, AtomKind, CaseMatching, Normalization},
    Matcher,
};

use super::{protocol::Command, Agent, CLEAR_COMMAND};
use crate::{
    handlers::completion::{
        local_completion_transaction, CompletionItem, CompletionItems, CompletionResponse,
    },
    ui::walk_files,
};

/// How many items are offered. The list is updated with every key, so the rest isn't lost.
const MAX_ITEMS: usize = 100;
/// How many files of a project are looked at.
const MAX_FILES: usize = 200_000;
/// How long the list of files is used before the project is read again.
const FILES_AGE: Duration = Duration::from_secs(10);

/// What is being typed before the cursor.
#[derive(Debug, PartialEq, Eq)]
enum Query {
    Command(String),
    /// The value of a setting.
    Value {
        command: String,
        value: String,
    },
    File(String),
}

impl Query {
    fn parse(before: RopeSlice) -> Option<Self> {
        let before = before.to_string();
        let start = before.rfind(char::is_whitespace).map_or(0, |index| {
            index + before[index..].chars().next().unwrap().len_utf8()
        });
        let (rest, word) = (before[..start].trim_start(), &before[start..]);
        if let Some(file) = word.strip_prefix('@') {
            return Some(Self::File(file.into()));
        }
        // commands are only recognized at the start
        if rest.is_empty() {
            return word
                .strip_prefix('/')
                .map(|name| Self::Command(name.into()));
        }
        let command = rest.strip_prefix('/')?.trim_end();
        let is_first = !command.is_empty() && !command.contains(char::is_whitespace);
        is_first.then(|| Self::Value {
            command: command.into(),
            value: word.into(),
        })
    }

    fn typed(&self) -> &str {
        match self {
            Self::Command(typed) | Self::File(typed) | Self::Value { value: typed, .. } => typed,
        }
    }
}

/// Whether there may be something to complete at the end of `before`.
pub fn is_trigger(before: RopeSlice) -> bool {
    Query::parse(before).is_some()
}

/// The length of what the completions are filtered by, in chars.
pub fn typed_len(before: RopeSlice) -> usize {
    Query::parse(before).map_or(0, |query| query.typed().chars().count())
}

#[derive(Debug)]
struct Item {
    /// What is inserted, without the space after it.
    text: String,
    kind: &'static str,
    documentation: Option<String>,
}

#[derive(Debug)]
struct FileList {
    read_at: Instant,
    root: PathBuf,
    /// Relative to the root.
    paths: Arc<Vec<String>>,
}

/// The files of the project that were read last.
#[derive(Debug, Clone, Default)]
pub struct Files(Arc<Mutex<Option<FileList>>>);

impl Files {
    fn get(
        &self,
        root: &Path,
        config: &FilePickerConfig,
        handle: &TaskHandle,
    ) -> Option<Arc<Vec<String>>> {
        let mut cached = self.0.lock().unwrap();
        if let Some(list) = &*cached {
            if list.read_at.elapsed() < FILES_AGE && list.root == root {
                return Some(list.paths.clone());
            }
        }
        let mut files = Vec::new();
        for entry in walk_files(root, config).build().flatten() {
            if handle.is_canceled() {
                return None;
            }
            let Ok(path) = entry.path().strip_prefix(root) else {
                continue;
            };
            let Some(mut path) = path.to_str().map(String::from) else {
                continue;
            };
            // a mention ends at the first space
            if path.is_empty() || path.contains(char::is_whitespace) {
                continue;
            }
            if entry.path().is_dir() {
                path.push(std::path::MAIN_SEPARATOR);
            }
            files.push(path);
            if files.len() == MAX_FILES {
                break;
            }
        }
        // what is close to the root is more likely to be meant
        files.sort_by_cached_key(|path| {
            let depth = path.trim_end_matches(std::path::MAIN_SEPARATOR);
            (
                depth.matches(std::path::MAIN_SEPARATOR).count(),
                path.clone(),
            )
        });
        let files = Arc::new(files);
        *cached = Some(FileList {
            read_at: Instant::now(),
            root: root.into(),
            paths: files.clone(),
        });
        Some(files)
    }
}

/// The best matches for what was typed. Items that match equally well stay in their order.
fn best_matches<T: AsRef<str>>(typed: &str, items: impl IntoIterator<Item = T>) -> Vec<T> {
    if typed.is_empty() {
        return items.into_iter().take(MAX_ITEMS).collect();
    }
    let mut matcher = Matcher::new(nucleo::Config::DEFAULT.match_paths());
    let pattern = Atom::new(
        typed,
        CaseMatching::Ignore,
        Normalization::Smart,
        AtomKind::Fuzzy,
        false,
    );
    let matches = pattern.match_list(items, &mut matcher);
    let matches = matches.into_iter().take(MAX_ITEMS);
    matches.map(|(item, _)| item).collect()
}

impl AsRef<str> for Item {
    fn as_ref(&self) -> &str {
        &self.text
    }
}

fn command_item(command: &Command) -> Item {
    let hint = command.input.as_ref().map(|input| input.hint.trim());
    let mut documentation = String::new();
    if let Some(hint) = hint.filter(|hint| !hint.is_empty()) {
        documentation = format!("`/{} {hint}`\n\n", command.name);
    }
    documentation += &command.description;
    Item {
        text: command.name.clone(),
        kind: "command",
        documentation: Some(documentation),
    }
}

impl Agent {
    fn commands(&self) -> Vec<Item> {
        let Some(session) = &self.session else {
            return Vec::new();
        };
        let mut items: Vec<_> = session
            .options
            .iter()
            .map(|option| {
                let current = option.current().map_or("unknown", |choice| &choice.name);
                let description = option.description.as_deref().unwrap_or(&option.name);
                Item {
                    text: option.id.clone(),
                    kind: "setting",
                    documentation: Some(format!("{description}\n\nNow: {current}")),
                }
            })
            .collect();
        items.push(Item {
            text: CLEAR_COMMAND.into(),
            kind: "command",
            documentation: Some("Start a new conversation".into()),
        });
        for command in &session.commands {
            if !items.iter().any(|item| item.text == command.name) {
                items.push(command_item(command));
            }
        }
        items
    }

    fn values(&self, command: &str) -> Vec<Item> {
        let options = self.session.as_ref().map(|session| &session.options);
        let option = options.and_then(|options| options.iter().find(|option| option.id == command));
        let Some(option) = option else {
            return Vec::new();
        };
        let choices = option.choices().map(|choice| {
            let description = choice.description.as_deref().unwrap_or_default();
            Item {
                text: choice.value.clone(),
                kind: if option.is_current(choice) {
                    "current"
                } else {
                    "value"
                },
                documentation: Some(format!("{}\n\n{description}", choice.name)),
            }
        });
        choices.collect()
    }

    fn query(&self, editor: &Editor) -> Option<Query> {
        let (view, doc) = current_ref!(editor);
        if !doc.is_agent_prompt() {
            return None;
        }
        let text = doc.text().slice(..);
        let cursor = doc.selection(view.id).primary().cursor(text);
        Query::parse(text.slice(..cursor))
    }

    /// Whether what was typed can be used as it is, although there are completions for it.
    pub fn is_typed_out(&self, editor: &Editor) -> bool {
        let is_in = |items: Vec<Item>, typed: &str| items.iter().any(|item| item.text == typed);
        match self.query(editor) {
            Some(Query::Command(name)) => is_in(self.commands(), &name),
            Some(Query::Value { command, value }) => is_in(self.values(&command), &value),
            Some(Query::File(path)) => !path.is_empty() && Path::new(&path).exists(),
            None => true,
        }
    }

    /// Finds completions for what is before the cursor in the message.
    pub fn complete(
        &self,
        editor: &Editor,
        handle: TaskHandle,
        savepoint: Arc<SavePoint>,
    ) -> Option<impl FnOnce() -> CompletionResponse> {
        let query = self.query(editor)?;
        let (view, doc) = current_ref!(editor);
        let text = doc.text().clone();
        let selection = doc.selection(view.id).clone();
        let root = helix_stdx::env::current_working_dir();
        let config = editor.config().file_picker.clone();
        let files = self.files.clone();

        let mut open = Vec::new();
        let items = match &query {
            Query::Command(_) => self.commands(),
            Query::Value { command, value } => {
                let values = self.values(command);
                // nothing is left to complete
                if values.iter().any(|item| item.text == *value) {
                    return None;
                }
                values
            }
            Query::File(_) => {
                let mut documents: Vec<_> = editor.documents().collect();
                documents.sort_by_key(|doc| std::cmp::Reverse(doc.focused_at));
                let paths = documents.into_iter().filter_map(|doc| doc.path());
                open = paths
                    .filter_map(|path| path.strip_prefix(&root).ok()?.to_str().map(String::from))
                    .filter(|path| !path.contains(char::is_whitespace))
                    .collect();
                Vec::new()
            }
        };

        Some(move || {
            let typed = query.typed();
            let items = match &query {
                Query::File(_) => {
                    let all = files.get(&root, &config, &handle).unwrap_or_default();
                    let others = all.iter().filter(|path| !open.contains(path));
                    let paths = open.iter().chain(others).map(String::as_str);
                    let paths = best_matches(typed, paths).into_iter();
                    paths
                        .map(|path| Item {
                            text: path.into(),
                            kind: if path.ends_with(std::path::MAIN_SEPARATOR) {
                                "folder"
                            } else {
                                "file"
                            },
                            documentation: None,
                        })
                        .collect()
                }
                _ => best_matches(typed, items),
            };
            let items = items.into_iter().map(|item: Item| {
                let mut new_text = item.text.clone();
                // directories and values may go on
                if item.kind == "file" || matches!(query, Query::Command(_)) {
                    new_text.push(' ');
                }
                let transaction = local_completion_transaction(
                    &text,
                    &selection,
                    typed,
                    typed.chars().count(),
                    &new_text,
                );
                CompletionItem::Other(core::CompletionItem {
                    transaction,
                    label: item.text.into(),
                    kind: item.kind.into(),
                    documentation: item.documentation,
                    provider: CompletionProvider::Agent,
                })
            });
            let items: Vec<_> = items.collect();
            CompletionResponse {
                provider: CompletionProvider::Agent,
                context: ResponseContext {
                    // the list is limited, and other files can match better after the next key
                    is_incomplete: !items.is_empty(),
                    priority: 0,
                    savepoint,
                },
                items: CompletionItems::Other(items),
            }
        })
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn queries() {
        let parse = |text: &str| Query::parse(text.into());
        let command = |name: &str| Some(Query::Command(name.into()));
        let file = |path: &str| Some(Query::File(path.into()));
        let value = |command: &str, value: &str| {
            let (command, value) = (command.into(), value.into());
            Some(Query::Value { command, value })
        };
        assert_eq!(parse("/"), command(""));
        assert_eq!(parse("\n /mo"), command("mo"));
        assert_eq!(parse("/mode "), value("mode", ""));
        assert_eq!(parse("/mode pl"), value("mode", "pl"));
        assert_eq!(parse("/mode plan now"), None);
        assert_eq!(parse("a /mo"), None);
        assert_eq!(parse("a b"), None);
        assert_eq!(parse(""), None);
        assert_eq!(parse("@"), file(""));
        assert_eq!(parse("see\u{3000}@src/m"), file("src/m"));
        assert_eq!(parse("/review @a.b"), file("a.b"));
        assert_eq!(parse("me@example"), None);
        assert_eq!(typed_len("see @äb".into()), 2);
        assert!(is_trigger("@".into()) && !is_trigger("@a ".into()));
    }

    #[test]
    fn matches() {
        let items = ["src/main.rs", "src/ui/menu.rs", "README.md"];
        assert_eq!(best_matches("", items), items);
        assert_eq!(best_matches("MENU", items), ["src/ui/menu.rs"]);
        assert_eq!(best_matches("s/main", items), ["src/main.rs"]);
        assert!(best_matches("xyz", items).is_empty());
    }
}
