//! A file tree docked beside the splits, which is edited like any other text.
//!
//! The listing is a document without a path in a view that is docked in the editor's
//! [`Tree`](helix_view::Tree). Nothing happens on the disk until the changes are written and
//! confirmed:
//!
//! - [`listing`] traces the lines back to the entries that they were listed for, and turns the
//!   difference into operations.
//! - [`apply`] checks the operations and makes them on the disk.
//! - [`confirm`] asks before that is done.

mod apply;
mod confirm;
mod listing;

use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use helix_core::{Selection, Transaction};
use helix_view::{
    doc_mut,
    document::Mode,
    editor::{Action, FileOperation},
    input::KeyEvent,
    tree::DockKind,
    view_mut, DocumentId, Editor, ViewId,
};

use crate::{
    compositor::{self, Compositor},
    key,
    ui::EditorView,
};

use apply::Failure;
use confirm::Confirm;
use listing::{map_path, Listing, Op, Selected};

const DOUBLE_CLICK: Duration = Duration::from_millis(500);

/// What a command that saves or closes a buffer does to the file tree.
#[derive(Debug, Clone, Copy)]
pub enum Request {
    /// Apply the changes, after they were confirmed.
    Write {
        close: bool,
    },
    /// Close the pane. Asks what to do with changes.
    Close,
    /// Close the pane and drop the changes.
    Discard,
    Reload,
}

/// Passes a request on to the file tree, which may open a popup.
pub fn request(compositor: &mut Compositor, editor: &mut Editor, request: Request) {
    let Some(view) = compositor.find::<EditorView>() else {
        return;
    };
    if let Some(popup) = view.file_tree.request(editor, request) {
        compositor.replace_or_push(confirm::ID, popup);
    }
}

/// Opens and focuses the file tree, or closes it.
pub fn toggle(compositor: &mut Compositor, editor: &mut Editor) {
    if editor.tree.docked(DockKind::FileTree).is_some() {
        request(compositor, editor, Request::Close);
    } else {
        focus(compositor, editor);
    }
}

/// Moves the focus to the file tree, and opens it first if it's closed.
pub fn focus(compositor: &mut Compositor, editor: &mut Editor) {
    let Some(view) = compositor.find::<EditorView>() else {
        return;
    };
    if let Err(err) = view.file_tree.open(editor) {
        editor.set_error(format!("Unable to open the file tree: {err}"));
        return;
    }
    let Some(view_id) = editor.tree.docked(DockKind::FileTree) else {
        return;
    };
    if editor.tree.is_visible(view_id) {
        view.focus_view(editor, view_id);
    } else {
        editor.set_error("Not enough room for the file tree");
    }
}

/// The listing that is shown.
struct Pane {
    view: ViewId,
    doc: DocumentId,
    listing: Listing,
    /// The last revision that the listing knows about.
    revision: usize,
    /// Whether the changes since then were made in insert mode.
    is_typed: bool,
    had_focus: bool,
    /// The entries that were yanked to each register. `None` is the default register.
    yanked: HashMap<Option<char>, Vec<(usize, String)>>,
    last_click: Option<(Instant, usize)>,
}

#[derive(Default)]
pub struct FileTree {
    pane: Option<Pane>,
    /// The directory that was shown last, and the directories that were open in it.
    closed: Option<(PathBuf, HashSet<PathBuf>)>,
}

impl Pane {
    /// Commits the changes to the document and learns what they mean.
    fn update(&mut self, editor: &mut Editor) {
        let view = view_mut!(editor, self.view);
        let doc = doc_mut!(editor, &self.doc);
        doc.append_changes_to_history(view);
        let revision = doc.get_current_revision();
        if revision == self.revision {
            return;
        }

        let history = doc.history.take();
        let mut unknown = Vec::new();
        let mut current = revision;
        // The first revision is known, as each listing gets its own document.
        while !self.listing.is_known(current) && current > 0 {
            unknown.push(current);
            current = history.revision(current).0;
        }
        let yanked: Vec<_> = self.yanked.values().flatten().cloned().collect();
        for &new in unknown.iter().rev() {
            let (parent, transaction) = history.revision(new);
            self.listing
                .add_revision(new, parent, transaction.changes(), &yanked, self.is_typed);
        }
        doc.history.set(history);
        self.revision = revision;
        self.is_typed = false;
        // Going back to what is on the disk by hand isn't a change.
        if self.listing.diff(revision).is_ok_and(|ops| ops.is_empty()) {
            doc.reset_modified();
        }
    }

    /// Like [`Self::update`], but also if the changes are still being typed.
    fn update_now(&mut self, editor: &mut Editor) {
        self.is_typed |= editor.mode == Mode::Insert && editor.tree.focus == self.view;
        self.update(editor);
    }

    fn is_modified(&self, editor: &Editor) -> bool {
        editor.documents[&self.doc].is_modified()
    }

    fn cursor_line(&self, editor: &Editor) -> usize {
        let doc = &editor.documents[&self.doc];
        doc.selection(self.view)
            .primary()
            .cursor_line(doc.text().slice(..))
    }

    /// Puts the cursor on the name in a line.
    fn select_line(&self, editor: &mut Editor, line: usize) {
        let doc = doc_mut!(editor, &self.doc);
        let text = doc.text();
        let line = line.min(text.len_lines().saturating_sub(1));
        let indent = text
            .line(line)
            .chars()
            .take_while(|c| matches!(c, ' ' | '\t'))
            .count();
        let pos = text.line_to_char(line) + indent;
        doc.set_selection(self.view, Selection::point(pos));
        editor.ensure_cursor_in_view(self.view);
    }

    fn select_path(&self, editor: &mut Editor, path: &Path) {
        if let Some((line, _)) = self.listing.find(self.revision, path) {
            self.select_line(editor, line);
        }
    }

    /// Opens or closes the directory on a line.
    fn toggle(&mut self, editor: &mut Editor, line: usize) {
        let toggle = match self.listing.toggle(self.revision, line) {
            Ok(toggle) => toggle,
            Err(err) => return editor.set_error(err),
        };
        let view = view_mut!(editor, self.view);
        let doc = doc_mut!(editor, &self.doc);
        let text = doc.text();
        let start = text.line_to_char(toggle.lines.start);
        let end = text.line_to_char(toggle.lines.end);
        let mut insert = toggle.text.clone();
        // the last line can lack a line break
        if !insert.is_empty() && start > 0 && text.char(start - 1) != '\n' {
            insert.pop();
            insert.insert(0, '\n');
        }
        if start < end || !insert.is_empty() {
            let change = (start, end, (!insert.is_empty()).then(|| insert.into()));
            let transaction = Transaction::change(text, [change].into_iter());
            doc.apply(&transaction, self.view);
            doc.append_changes_to_history(view);
        } else if self.listing.is_expanded(self.revision, line) {
            // it has nothing to hide
        } else {
            editor.set_status("The directory is empty");
        }
        let doc = doc_mut!(editor, &self.doc);
        self.revision = doc.get_current_revision();
        self.listing.add_toggle(self.revision, toggle, doc.text());
        if self
            .listing
            .diff(self.revision)
            .is_ok_and(|ops| ops.is_empty())
        {
            doc.reset_modified();
        }
        editor.ensure_cursor_in_view(self.view);
    }

    /// Opens the file on the line of the cursor, or opens or closes the directory.
    fn activate(&mut self, editor: &mut Editor) {
        self.update(editor);
        let line = self.cursor_line(editor);
        match self.listing.selected(self.revision, line) {
            Selected::Nothing => (),
            Selected::New => editor.set_status("This isn't on the disk yet, :w writes it"),
            Selected::Directory => self.toggle(editor, line),
            Selected::File(path) => open_file(editor, path, Action::Replace),
        }
    }

    /// Opens the files on all selected lines.
    fn open_selected(&mut self, editor: &mut Editor, action: Action) {
        self.update(editor);
        let doc = &editor.documents[&self.doc];
        let lines = doc.selection(self.view).line_ranges(doc.text().slice(..));
        let paths: Vec<_> = lines
            .flat_map(|(start, end)| start..=end)
            .filter_map(|line| match self.listing.selected(self.revision, line) {
                Selected::File(path) => Some(path),
                _ => None,
            })
            .collect();
        if paths.is_empty() {
            editor.set_error("No file is selected");
        }
        for path in paths {
            open_file(editor, path, action);
        }
    }

    /// Moves the cursor to the directory that the entry is in.
    fn go_to_parent(&self, editor: &mut Editor) {
        let text = editor.documents[&self.doc].text();
        let indent = |line: usize| {
            text.line(line)
                .chars()
                .position(|c| !c.is_whitespace())
                .unwrap_or(usize::MAX)
        };
        let line = self.cursor_line(editor);
        let current = indent(line);
        if let Some(parent) = (0..line).rev().find(|&line| indent(line) < current) {
            self.select_line(editor, parent);
        }
    }

    /// Reads the directories again unless they are still the same. This drops all changes, and
    /// the history. `path` is the entry to put the cursor on.
    fn refresh(
        &mut self,
        editor: &mut Editor,
        open: HashSet<PathBuf>,
        path: Option<&Path>,
    ) -> io::Result<()> {
        let config = editor.config().file_explorer.clone();
        let root = self.listing.root().to_path_buf();
        let (listing, text) = Listing::read(root.clone(), &config, open)?;
        if self.listing.is_same(self.revision, &listing) {
            return Ok(());
        }

        let line = self.cursor_line(editor);
        let path = path
            .map(Path::to_path_buf)
            .or_else(|| self.listing.path_on_line(self.revision, line));
        let doc = &editor.documents[&self.doc];
        let top = doc.text().char_to_line(
            doc.view_offset(self.view)
                .anchor
                .min(doc.text().len_chars()),
        );
        *self = show(editor, listing, &text);
        let doc = doc_mut!(editor, &self.doc);
        let top = top.min(doc.text().len_lines().saturating_sub(1));
        let mut offset = doc.view_offset(self.view);
        offset.anchor = doc.text().line_to_char(top);
        doc.set_view_offset(self.view, offset);
        match path.and_then(|path| self.listing.find(self.revision, &path)) {
            Some((line, _)) => self.select_line(editor, line),
            None => self.select_line(editor, line),
        }
        Ok(())
    }

    /// Checks the changes against the disk and the open buffers.
    fn validate(&self, editor: &Editor, ops: &[Op]) -> Result<(), String> {
        apply::validate(ops, self.listing.root())?;
        for id in replaced_documents(editor, ops) {
            let doc = &editor.documents[&id];
            if doc.is_modified() {
                return Err(format!(
                    "{} would be replaced, but it's open with unsaved changes",
                    doc.display_name()
                ));
            }
        }
        Ok(())
    }

    /// Describes the changes for the confirmation.
    fn describe(&self, editor: &Editor, ops: &[Op]) -> Vec<confirm::Line> {
        let show = |path: &Path, is_dir: bool| {
            format!(
                "{}{}",
                self.listing.relative(path),
                if is_dir { "/" } else { "" }
            )
        };
        ops.iter()
            .map(|op| match op {
                Op::Delete { path, is_dir } => {
                    let mut text = show(path, *is_dir);
                    if path.is_symlink() {
                        text.push_str(" (only the link)");
                    } else if *is_dir {
                        // what is moved out of the directory is kept
                        let kept: usize = ops
                            .iter()
                            .filter_map(|op| match op {
                                Op::Move { from, .. } if from.starts_with(path) => Some(from),
                                _ => None,
                            })
                            .map(|from| {
                                let is_link = from.is_symlink();
                                1 + if is_link {
                                    0
                                } else {
                                    apply::count_entries(from)
                                }
                            })
                            .sum();
                        match apply::count_entries(path).saturating_sub(kept) {
                            0 => (),
                            1 => text.push_str(" and the entry in it"),
                            count => text.push_str(&format!(" and all {count} entries in it")),
                        }
                    }
                    let is_unsaved = editor.documents().any(|doc| {
                        doc.is_modified() && doc.path().is_some_and(|other| other.starts_with(path))
                    });
                    if is_unsaved {
                        text.push_str(" (the unsaved buffer stays open)");
                    }
                    confirm::Line::new("delete", text, true)
                }
                Op::Move { from, to, is_dir } => {
                    let verb = if from.parent() == to.parent() {
                        "rename"
                    } else {
                        "move"
                    };
                    let text = format!("{} -> {}", show(from, *is_dir), show(to, *is_dir));
                    confirm::Line::new(verb, text, false)
                }
                Op::Copy { from, to, is_dir } => {
                    let text = format!("{} -> {}", show(from, *is_dir), show(to, *is_dir));
                    confirm::Line::new("copy", text, false)
                }
                Op::Create { path, is_dir } => {
                    confirm::Line::new("create", show(path, *is_dir), false)
                }
            })
            .collect()
    }

    /// Makes the changes that were confirmed. Returns a warning if something is left to do.
    fn apply(
        &mut self,
        cx: &mut compositor::Context,
        ops: &[Op],
        lines: &[confirm::Line],
    ) -> Result<Option<String>, String> {
        // A file that is still being written must not turn up again in its old place.
        cx.block_try_flush_writes().map_err(|err| err.to_string())?;
        let editor = &mut *cx.editor;
        self.update_now(editor);
        let is_same = self
            .listing
            .diff(self.revision)
            .is_ok_and(|current| current == ops);
        self.validate(editor, ops)?;
        if !is_same || self.describe(editor, ops) != lines {
            return Err("The files changed in the meantime, check the changes again".into());
        }

        for op in ops {
            editor.will_change_file(&file_operation(op));
        }
        // language servers can edit files too
        self.validate(editor, ops)?;
        let replaced = replaced_documents(editor, ops);

        let path = self
            .listing
            .path_on_line(self.revision, self.cursor_line(editor));
        let root = self.listing.root();
        let mut open: HashSet<_> = self
            .listing
            .open_directories(self.revision)
            .iter()
            .filter_map(|path| map_path(ops, path))
            .collect();
        // show where things went
        for target in ops.iter().filter_map(Op::target) {
            let above = target.ancestors().skip(1);
            open.extend(
                above
                    .take_while(|path| *path != root)
                    .map(Path::to_path_buf),
            );
        }
        let warning = match apply::execute(ops, root) {
            Ok(warning) => warning,
            Err(Failure { message, is_undone }) => {
                if !is_undone {
                    if let Err(err) = self.refresh(editor, open, path.as_deref()) {
                        log::error!("unable to refresh the file tree: {err}");
                    }
                }
                return Err(message);
            }
        };

        let moved: Vec<_> = editor
            .documents()
            .filter(|doc| !replaced.contains(&doc.id()))
            .filter_map(|doc| {
                let old = doc.path()?;
                let new = map_path(ops, old)?;
                (new != *old).then_some((doc.id(), new))
            })
            .collect();
        for id in replaced {
            // it has no changes, or this would have been refused
            let _ = editor.close_document(id, false);
        }
        for (id, path) in moved {
            editor.set_doc_path(id, &path);
        }
        for op in ops {
            editor.did_change_file(&file_operation(op));
        }
        if let Err(err) = self.refresh(editor, open, path.as_deref()) {
            return Ok(Some(format!(
                "The changes were made, but the file tree can't be read: {err}"
            )));
        }
        Ok(warning)
    }
}

fn file_operation(op: &Op) -> FileOperation<'_> {
    match *op {
        Op::Delete { ref path, is_dir } => FileOperation::Delete { path, is_dir },
        Op::Move {
            ref from,
            ref to,
            is_dir,
        } => FileOperation::Rename {
            old: from,
            new: to,
            is_dir,
        },
        Op::Copy { ref to, is_dir, .. } => FileOperation::Create { path: to, is_dir },
        Op::Create { ref path, is_dir } => FileOperation::Create { path, is_dir },
    }
}

/// The buffers whose path will belong to another file.
fn replaced_documents(editor: &Editor, ops: &[Op]) -> Vec<DocumentId> {
    editor
        .documents()
        .filter(|doc| {
            doc.path().is_some_and(|path| {
                map_path(ops, path).is_none_or(|new| new == *path)
                    && ops
                        .iter()
                        .filter_map(Op::target)
                        .any(|target| path.starts_with(target))
            })
        })
        .map(|doc| doc.id())
        .collect()
}

fn open_file(editor: &mut Editor, path: &Path, action: Action) {
    if let Err(err) = editor.open(path, action) {
        editor.set_error(format!("Unable to open \"{}\": {err}", path.display()));
    }
}

/// Puts a listing that was just read into the pane.
fn show(editor: &mut Editor, mut listing: Listing, text: &str) -> Pane {
    let name = listing
        .root()
        .file_name()
        .map_or_else(|| "/".into(), |name| format!("{}/", name.to_string_lossy()));
    let (view, doc) = editor.set_file_tree(name, text);
    let revision = doc_mut!(editor, &doc).get_current_revision();
    listing.set_initial_revision(revision);
    Pane {
        view,
        doc,
        listing,
        revision,
        is_typed: false,
        had_focus: editor.tree.focus == view,
        yanked: HashMap::new(),
        last_click: None,
    }
}

impl FileTree {
    /// Shows the workspace with the file of the current buffer selected, if it's closed.
    fn open(&mut self, editor: &mut Editor) -> io::Result<()> {
        self.sync(editor);
        if self.pane.is_some() {
            return Ok(());
        }
        let root = helix_loader::find_workspace().0;
        let mut open = match self.closed.take() {
            Some((old, open)) if old == root => open,
            _ => HashSet::new(),
        };
        let file = helix_view::doc!(editor).path().map(Path::to_path_buf);
        if let Some(rest) = file.as_ref().and_then(|file| file.strip_prefix(&root).ok()) {
            let directories = rest.ancestors().skip(1).filter(|dir| *dir != Path::new(""));
            open.extend(directories.map(|dir| root.join(dir)));
        }
        let config = editor.config().file_explorer.clone();
        let (listing, text) = Listing::read(root, &config, open)?;
        let pane = show(editor, listing, &text);
        match file {
            Some(file) => pane.select_path(editor, &file),
            None => pane.select_line(editor, 0),
        }
        self.pane = Some(pane);
        Ok(())
    }

    /// Follows what was done in the editor since the last call.
    pub fn sync(&mut self, editor: &mut Editor) {
        let Some(pane) = &mut self.pane else {
            return;
        };
        if editor.tree.docked(DockKind::FileTree) != Some(pane.view) {
            let open = pane.listing.open_directories(pane.revision);
            self.closed = Some((pane.listing.root().to_path_buf(), open));
            self.pane = None;
            return;
        }
        let has_focus = editor.tree.focus == pane.view;
        if has_focus && editor.mode == Mode::Insert {
            // what is typed is one step, like for undo
            pane.is_typed = true;
            return;
        }
        pane.update(editor);
        let had_focus = std::mem::replace(&mut pane.had_focus, has_focus);
        if has_focus && !had_focus && !pane.is_modified(editor) {
            // pick up files that were added or removed in the meantime
            let open = pane.listing.open_directories(pane.revision);
            if let Err(err) = pane.refresh(editor, open, None) {
                editor.set_error(format!("Unable to refresh the file tree: {err}"));
            }
        }
    }

    /// The next changes come from repeating what was typed.
    pub fn mark_typed(&mut self, editor: &Editor) {
        if let Some(pane) = &mut self.pane {
            pane.is_typed |= editor.tree.focus == pane.view;
        }
    }

    fn focused(&mut self, editor: &Editor) -> Option<&mut Pane> {
        let pane = self.pane.as_mut()?;
        (editor.tree.focus == pane.view).then_some(pane)
    }

    /// Handles the keys that only the file tree has.
    pub fn handle_key(&mut self, editor: &mut Editor, key: KeyEvent) -> bool {
        let Some(pane) = self.focused(editor) else {
            return false;
        };
        match key {
            key!(Enter) => pane.activate(editor),
            key!('-') => pane.go_to_parent(editor),
            _ => return false,
        }
        true
    }

    /// Called before a command is executed. Returns whether it was handled.
    pub fn handle_command(
        &mut self,
        editor: &mut Editor,
        command: &str,
        register: Option<char>,
    ) -> bool {
        let is_yank = ["yank", "delete_selection", "change_selection"]
            .iter()
            .any(|prefix| command.starts_with(prefix))
            && !command.ends_with("_noyank");
        if is_yank {
            let register = if command.contains("clipboard") {
                Some('+')
            } else {
                register.filter(|&register| register != editor.config().default_yank_register)
            };
            let is_focused = self.focused(editor).is_some();
            if let Some(pane) = &mut self.pane {
                pane.yanked.remove(&register);
                if is_focused {
                    if editor.mode != Mode::Insert {
                        pane.update(editor);
                    }
                    let doc = &editor.documents[&pane.doc];
                    let lines = doc.selection(pane.view).line_ranges(doc.text().slice(..));
                    let lines = lines.flat_map(|(start, end)| start..=end);
                    let yanked = pane.listing.yank(pane.revision, lines);
                    pane.yanked.insert(register, yanked);
                }
            }
            return false;
        }

        let action = match command {
            "goto_file" => Action::Replace,
            "hsplit" | "goto_file_hsplit" => Action::HorizontalSplit,
            "vsplit" | "goto_file_vsplit" => Action::VerticalSplit,
            _ => return false,
        };
        match self.focused(editor) {
            Some(pane) => pane.open_selected(editor, action),
            None => return false,
        }
        true
    }

    /// Called after a click put the cursor somewhere. A double click opens the entry.
    pub fn click(&mut self, editor: &mut Editor) {
        self.sync(editor);
        let Some(pane) = self.focused(editor) else {
            return;
        };
        let line = pane.cursor_line(editor);
        let now = Instant::now();
        match pane.last_click.take() {
            Some((time, last)) if last == line && now - time < DOUBLE_CLICK => {
                pane.activate(editor)
            }
            _ => pane.last_click = Some((now, line)),
        }
    }

    fn request(&mut self, editor: &mut Editor, request: Request) -> Option<Confirm> {
        let pane = self.pane.as_mut()?;
        if editor.tree.docked(DockKind::FileTree) != Some(pane.view) {
            return None;
        }
        pane.update_now(editor);
        let close = match request {
            Request::Discard => {
                editor.close(pane.view);
                self.sync(editor);
                return None;
            }
            Request::Reload if pane.is_modified(editor) => {
                editor.set_error("The file tree has changes, apply them with :w or undo them");
                return None;
            }
            Request::Reload => {
                let open = pane.listing.open_directories(pane.revision);
                if let Err(err) = pane.refresh(editor, open, None) {
                    editor.set_error(format!("Unable to refresh the file tree: {err}"));
                }
                return None;
            }
            Request::Close => true,
            Request::Write { close } => close,
        };

        let ops = match pane.listing.diff(pane.revision) {
            Ok(ops) => ops,
            Err(err) => {
                let (view, line) = (pane.view, err.line);
                pane.select_line(editor, line);
                editor.focus(view);
                editor.set_error(format!("Line {}: {}", line + 1, err.message));
                return None;
            }
        };
        if ops.is_empty() {
            if close {
                editor.close(pane.view);
                self.sync(editor);
            } else {
                editor.set_status("The file tree has no changes");
            }
            return None;
        }
        if let Err(err) = pane.validate(editor, &ops) {
            editor.set_error(err);
            return None;
        }
        let lines = pane.describe(editor, &ops);
        Some(Confirm::new(ops, lines, close))
    }

    /// Makes the changes that were confirmed.
    fn apply(
        &mut self,
        cx: &mut compositor::Context,
        ops: &[Op],
        lines: &[confirm::Line],
        close: bool,
    ) {
        let Some(pane) = &mut self.pane else {
            return;
        };
        match pane.apply(cx, ops, lines) {
            Ok(warning) => {
                match warning {
                    Some(warning) => cx.editor.set_error(warning),
                    None => cx.editor.set_status(match ops.len() {
                        1 => "Made 1 change".to_string(),
                        count => format!("Made {count} changes"),
                    }),
                }
                if close {
                    cx.editor.close(pane.view);
                }
                self.sync(cx.editor);
            }
            Err(err) => cx.editor.set_error(err),
        }
    }
}
