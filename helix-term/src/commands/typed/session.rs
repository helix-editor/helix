//! Explicit, per-user sessions. Never evaluate a saved path as a command.
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context as _};
use helix_core::{coords_at_pos, pos_at_coords, Position, Selection};
use helix_view::{editor::Action, Editor};
use serde::{Deserialize, Serialize};

use super::{compositor, Args, PromptEvent};

#[derive(Deserialize, Serialize)]
struct Entry {
    path: PathBuf,
    row: usize,
    col: usize,
}

#[derive(Deserialize, Serialize)]
struct Session {
    version: u8,
    // Least recently focused first. Restore the active file last.
    files: Vec<Entry>,
}

fn session_dir() -> PathBuf {
    helix_loader::data_dir().join("sessions")
}

fn valid_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn session_path(name: &str) -> anyhow::Result<PathBuf> {
    ensure!(
        valid_name(name),
        "Expected 1–64 ASCII letters, digits, underscores or hyphens, without a leading hyphen"
    );
    Ok(session_dir().join(format!("session-{name}.json")))
}

fn names(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let filename = entry.file_name();
            let name = filename
                .to_str()?
                .strip_prefix("session-")?
                .strip_suffix(".json")?;
            (valid_name(name) && entry.file_type().ok()?.is_file()).then(|| name.to_owned())
        })
        .collect();
    names.sort_unstable();
    names
}

pub(super) fn complete(_editor: &Editor, input: &str) -> Vec<crate::ui::prompt::Completion> {
    helix_core::fuzzy::fuzzy_match(input, names(&session_dir()), false)
        .into_iter()
        .map(|(name, _)| (0.., name.into()))
        .collect()
}

impl Session {
    fn capture(editor: &Editor) -> Self {
        let focus = view!(editor);
        let mut docs: Vec<_> = editor.documents().collect();
        docs.sort_by_key(|doc| (doc.id() == focus.doc, doc.focused_at));
        let files = docs
            .into_iter()
            .filter_map(|doc| {
                let path = doc.path()?.to_owned();
                if !path.is_file() {
                    return None;
                }
                let view_id = if doc.id() == focus.doc {
                    focus.id
                } else {
                    editor
                        .tree
                        .views()
                        .find(|(view, _)| view.doc == doc.id())
                        .map_or(focus.id, |(view, _)| view.id)
                };
                let text = doc.text().slice(..);
                let pos = doc
                    .selections()
                    .get(&view_id)
                    .or_else(|| {
                        editor
                            .tree
                            .views()
                            .find_map(|(view, _)| doc.selections().get(&view.id))
                    })
                    .map(|sel| coords_at_pos(text, sel.primary().cursor(text)))
                    .unwrap_or_default();
                Some(Entry {
                    path,
                    row: pos.row,
                    col: pos.col,
                })
            })
            .collect();
        Self { version: 1, files }
    }

    fn save(&self, path: &Path) -> anyhow::Result<()> {
        ensure!(!self.files.is_empty(), "No files to save in the session");
        let dir = path.parent().context("Invalid session path")?;
        fs::create_dir_all(dir)?;
        // Write next to the destination so a failed save leaves the last
        // good session intact. The temporary file is private by default.
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut temp, self)?;
        temp.persist(path)?;
        Ok(())
    }

    fn load(path: &Path) -> anyhow::Result<Self> {
        let session: Self = serde_json::from_slice(&fs::read(path)?)?;
        ensure!(session.version == 1, "Unsupported session version");
        ensure!(
            session.files.iter().all(|file| file.path.is_absolute()),
            "Session contains a relative path"
        );
        Ok(session)
    }

    fn restore(self, editor: &mut Editor) -> anyhow::Result<()> {
        let count = self.files.len();
        let mut restored = Vec::with_capacity(count);
        let view_id = view!(editor).id;
        for file in self.files {
            // Editor::open would create a new empty buffer for a deleted file.
            if !file.path.is_file() {
                continue;
            }
            let Ok(id) = editor.open(&file.path, Action::Load) else {
                continue;
            };
            let doc = doc_mut!(editor, &id);
            if !doc.is_modified() {
                let pos = Position {
                    row: file.row,
                    col: file.col,
                };
                let cursor = pos_at_coords(doc.text().slice(..), pos, true);
                doc.set_selection(view_id, Selection::point(cursor));
            }
            restored.push(id);
        }
        let (active, previous) = restored
            .split_last()
            .context("No files from the session could be opened")?;
        editor.switch(*active, Action::Replace);

        // Loading in the background avoids visiting every file. Rebuild
        // the alternate-buffer history for this view so `ga` works, too.
        let view = view_mut!(editor);
        view.docs_access_history.retain(|id| id != active);
        for &id in previous {
            if id != *active {
                view.add_to_history(id);
            }
        }
        editor.set_status(format!(
            "Restored {} files, skipped {}",
            restored.len(),
            count - restored.len()
        ));
        Ok(())
    }
}

pub(super) fn write(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        let path = session_path(&args[0])?;
        let session = Session::capture(cx.editor);
        session.save(&path)?;
        cx.editor.set_status(format!(
            "Saved {} files to session '{}'",
            session.files.len(),
            &args[0]
        ));
    }
    Ok(())
}

pub(super) fn read(
    cx: &mut compositor::Context,
    args: Args,
    event: PromptEvent,
) -> anyhow::Result<()> {
    if event == PromptEvent::Validate {
        let path = session_path(&args[0])?;
        Session::load(&path)
            .with_context(|| format!("Could not read session '{}'", &args[0]))?
            .restore(cx.editor)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_in_session_directory() {
        for name in [
            "",
            ".",
            "..",
            "-flag",
            "a/b",
            "../test",
            "a\\b",
            "file.json",
            "x:y",
            &"a".repeat(65),
        ] {
            assert!(session_path(name).is_err(), "accepted {name:?}");
        }
        assert!(session_path("project_2-test")
            .unwrap()
            .ends_with("sessions/session-project_2-test.json"));
        assert!(session_path(&"x".repeat(64)).is_ok());
    }

    #[test]
    fn complete_only_session_names() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        assert!(names(&dir.join("missing")).is_empty());
        for file in [
            "session-my_2.json",
            "session-a.json",
            "other.json",
            "session-.json",
            "session-a.json.tmp",
            "session-%{x}.json",
        ] {
            fs::write(dir.join(file), "")?;
        }
        fs::create_dir(dir.join("session-dir.json"))?;
        assert_eq!(names(dir), ["a", "my_2"]);
        Ok(())
    }

    #[test]
    fn reject_unreadable_state_before_opening_files() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("session.json");
        for bad in [
            r#"{"version":1,"files":["#,
            r#"{"version":2,"files":[]}"#,
            r#"{"version":1,"files":[{"path":"a","row":0,"col":0}]}"#,
        ] {
            fs::write(&path, bad)?;
            assert!(Session::load(&path).is_err());
        }
        Ok(())
    }

    #[test]
    fn empty_session_cannot_replace_a_saved_one() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sessions/test.json");
        let mut session = Session {
            version: 1,
            files: vec![Entry {
                path: dir.path().join("file"),
                row: 0,
                col: 0,
            }],
        };
        session.save(&path)?;
        session.files[0].row = 11;
        session.save(&path)?;
        session.files.clear();
        assert!(session.save(&path).is_err());
        assert_eq!(Session::load(&path)?.files[0].row, 11);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata()?.permissions().mode() & 0o077, 0);
        }
        Ok(())
    }
}
