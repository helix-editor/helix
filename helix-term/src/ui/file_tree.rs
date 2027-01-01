//! A file tree docked beside the editor's splits.
//!
//! The pane belongs to [`EditorView`](super::EditorView) rather than being a compositor layer, as
//! it takes its columns away from the splits and shares the keymap and the count with them.

use std::{
    borrow::Cow,
    collections::HashSet,
    io,
    path::{Path, PathBuf},
};

use helix_core::{
    regex::{Regex, RegexBuilder},
    Position,
};
use helix_view::{
    editor::{Action, FileExplorerConfig, FileTreeConfig, FileTreePosition},
    graphics::{CursorKind, Modifier, Rect},
    info::Info,
    input::KeyEvent,
    DocumentId, Editor, ViewId,
};
use tui::buffer::Buffer as Surface;

use crate::{
    compositor::{Component, Context, Event},
    ctrl, key,
    ui::{directory_entries, Prompt},
};

/// The narrowest pane worth drawing, and the columns that are always left to the editor.
const MIN_PANE_WIDTH: u16 = 10;
const MIN_EDITOR_WIDTH: u16 = 20;
/// One entry and the title.
const MIN_PANE_HEIGHT: u16 = 2;

#[derive(Debug)]
struct Row {
    path: PathBuf,
    /// The path relative to the directory above. It has several components when single-child
    /// directories are flattened.
    label: String,
    depth: usize,
    is_dir: bool,
}

/// What the editor has to do after the tree handled a key or a click.
#[derive(Debug)]
pub enum Outcome {
    Handled,
    /// The tree has no binding for the key.
    Unhandled,
    Open(PathBuf, Action),
    Unfocus,
}

struct Search {
    prompt: Prompt,
    /// The selected row when the search started.
    origin: usize,
}

pub struct FileTree {
    root: PathBuf,
    /// The visible entries, from top to bottom.
    rows: Vec<Row>,
    /// The open directories, including those inside of a closed one.
    expanded: HashSet<PathBuf>,
    selected: usize,
    offset: usize,
    visible: bool,
    /// The view and document that were current when the tree got focus. The focus is lost when
    /// either changes, for example because a picker opened a file.
    focus: Option<(ViewId, DocumentId)>,
    /// Whether `g` was pressed and the next key completes it.
    pending_goto: bool,
    search: Option<Search>,
    last_search: Option<Regex>,
    /// The options that `rows` were read with.
    config: FileExplorerConfig,
    /// The whole pane with its border, and the part that lists the entries, as last rendered.
    area: Rect,
    list: Rect,
    /// Whether the left mouse button was pressed in the pane and is still held.
    mouse_down: bool,
}

impl Default for FileTree {
    fn default() -> Self {
        Self {
            root: PathBuf::new(),
            rows: Vec::new(),
            expanded: HashSet::new(),
            selected: 0,
            offset: 0,
            visible: false,
            focus: None,
            pending_goto: false,
            search: None,
            last_search: None,
            config: FileExplorerConfig::default(),
            area: Rect::default(),
            list: Rect::default(),
            mouse_down: false,
        }
    }
}

/// Reads `dir` and the open directories below it.
fn read_rows(
    dir: &Path,
    depth: usize,
    config: &FileExplorerConfig,
    expanded: &mut HashSet<PathBuf>,
    rows: &mut Vec<Row>,
) -> io::Result<()> {
    // The directory walker skips what it can't read, which would look like an empty directory.
    std::fs::read_dir(dir)?;

    for (path, is_dir) in directory_entries(dir, config) {
        let label = path
            .strip_prefix(dir)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace(char::is_control, "\u{fffd}");
        rows.push(Row {
            path: path.clone(),
            label,
            depth,
            is_dir,
        });
        if is_dir
            && expanded.contains(&path)
            && read_rows(&path, depth + 1, config, expanded, rows).is_err()
        {
            expanded.remove(&path);
        }
    }
    Ok(())
}

/// Splits `area` into the pane, with its border, and what is left to the editor. Returns `None`
/// if there isn't enough room for both.
fn split_area(area: Rect, config: &FileTreeConfig) -> Option<(Rect, Rect)> {
    let room = area.width.saturating_sub(MIN_EDITOR_WIDTH);
    if room < MIN_PANE_WIDTH || area.height < MIN_PANE_HEIGHT {
        return None;
    }
    let width = config.width.clamp(MIN_PANE_WIDTH, room);
    Some(match config.position {
        FileTreePosition::Left => (area.with_width(width), area.clip_left(width)),
        FileTreePosition::Right => (area.clip_left(area.width - width), area.clip_right(width)),
    })
}

impl FileTree {
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn is_focused(&self) -> bool {
        self.focus.is_some()
    }

    pub fn is_searching(&self) -> bool {
        self.search.is_some()
    }

    /// Whether a pane fits on a screen of the given size.
    pub fn fits(screen: Rect, config: &FileTreeConfig) -> bool {
        // -1 for the commandline
        split_area(screen.clip_bottom(1), config).is_some()
    }

    /// Shows the tree of `root`. What was open in it stays open if it was shown before.
    pub fn open(&mut self, root: PathBuf, editor: &Editor) -> io::Result<()> {
        if self.root != root {
            *self = Self {
                root,
                ..Self::default()
            };
        }
        self.refresh(editor)?;
        self.visible = true;
        Ok(())
    }

    pub fn close(&mut self) {
        self.visible = false;
        self.unfocus();
    }

    pub fn focus(&mut self, editor: &Editor) {
        let view = helix_view::view!(editor);
        self.focus = Some((view.id, view.doc));
    }

    pub fn unfocus(&mut self) {
        self.focus = None;
        self.pending_goto = false;
        self.search = None;
    }

    /// Gives up the focus if the editor moved on to another view or document.
    pub fn sync_focus(&mut self, editor: &Editor) {
        if let Some((view_id, doc_id)) = self.focus {
            let current = editor.tree.try_get(editor.tree.focus);
            if current.is_none_or(|view| (view.id, view.doc) != (view_id, doc_id)) {
                self.unfocus();
            }
        }
    }

    /// Cancels a key sequence that was started in the tree.
    pub fn cancel_pending(&mut self) {
        self.pending_goto = false;
    }

    pub fn has_pending(&self) -> bool {
        self.pending_goto
    }

    /// Reads the open directories again, and keeps the selection on the same entry if it's still
    /// there.
    pub fn refresh(&mut self, editor: &Editor) -> io::Result<()> {
        self.config = editor.config().file_explorer.clone();
        let mut rows = Vec::new();
        read_rows(&self.root, 0, &self.config, &mut self.expanded, &mut rows)?;
        let selected = self
            .rows
            .get(self.selected)
            .and_then(|old| rows.iter().position(|row| row.path == old.path));
        self.rows = rows;
        self.select(selected.unwrap_or(self.selected));
        Ok(())
    }

    /// Opens the directories above `path` and selects it. Selects the closest directory if the
    /// entry itself isn't listed.
    pub fn reveal(&mut self, path: &Path) {
        let mut start = 0;
        while let Some(index) = self.rows[start..]
            .iter()
            .position(|row| row.path == path || (row.is_dir && path.starts_with(&row.path)))
            .map(|index| start + index)
        {
            self.select(index);
            if self.rows[index].path == path || self.expand(index).is_err() {
                break;
            }
            start = index + 1;
        }
    }

    fn select(&mut self, index: usize) {
        self.selected = index.min(self.rows.len().saturating_sub(1));
    }

    fn is_expanded(&self, row: &Row) -> bool {
        row.is_dir && self.expanded.contains(&row.path)
    }

    fn expand(&mut self, index: usize) -> io::Result<()> {
        let row = &self.rows[index];
        if !row.is_dir || self.is_expanded(row) {
            return Ok(());
        }
        let path = row.path.clone();
        let depth = row.depth + 1;
        let mut children = Vec::new();
        read_rows(
            &path,
            depth,
            &self.config,
            &mut self.expanded,
            &mut children,
        )?;
        self.expanded.insert(path);
        self.rows.splice(index + 1..index + 1, children);
        Ok(())
    }

    fn collapse(&mut self, index: usize) {
        let row = &self.rows[index];
        let depth = row.depth;
        self.expanded.remove(&row.path);
        let end = self.rows[index + 1..]
            .iter()
            .position(|row| row.depth <= depth)
            .map_or(self.rows.len(), |len| index + 1 + len);
        self.rows.drain(index + 1..end);
    }

    /// Opens or closes the selected directory, or opens the selected file.
    fn activate(&mut self, editor: &mut Editor) -> Outcome {
        let Some(row) = self.rows.get(self.selected) else {
            return Outcome::Handled;
        };
        if !row.is_dir {
            return Outcome::Open(row.path.clone(), Action::Replace);
        }
        if self.is_expanded(row) {
            self.collapse(self.selected);
        } else {
            self.expand_selected(editor);
        }
        Outcome::Handled
    }

    fn expand_selected(&mut self, editor: &mut Editor) {
        if let Err(err) = self.expand(self.selected) {
            let name = &self.rows[self.selected].label;
            editor.set_error(format!("Unable to read \"{name}\": {err}"));
        }
    }

    /// Opens the selected file in a new split.
    pub fn open_split(&self, action: Action) -> Outcome {
        match self.rows.get(self.selected) {
            Some(row) if !row.is_dir => Outcome::Open(row.path.clone(), action),
            _ => Outcome::Handled,
        }
    }

    /// Handles a key that isn't part of a pending sequence of the editor's keymap.
    pub fn handle_key(&mut self, key: KeyEvent, editor: &mut Editor) -> Outcome {
        let explicit_count = editor.count.map(|count| count.get());
        let count = explicit_count.unwrap_or(1);
        let page = (self.list.height as usize).max(1);
        let half_page = (page / 2).max(1);
        let last = self.rows.len().saturating_sub(1);

        if std::mem::take(&mut self.pending_goto) {
            editor.autoinfo = None;
            match key {
                key!('g') => self.select(count - 1),
                key!('e') => self.select(last),
                _ => (),
            }
            return Outcome::Handled;
        }

        match key {
            key!('j') | key!(Down) => self.select(self.selected.saturating_add(count)),
            key!('k') | key!(Up) => self.select(self.selected.saturating_sub(count)),
            ctrl!('d') => self.select(
                self.selected
                    .saturating_add(half_page.saturating_mul(count)),
            ),
            ctrl!('u') => self.select(
                self.selected
                    .saturating_sub(half_page.saturating_mul(count)),
            ),
            ctrl!('f') | key!(PageDown) => {
                self.select(self.selected.saturating_add(page.saturating_mul(count)))
            }
            ctrl!('b') | key!(PageUp) => {
                self.select(self.selected.saturating_sub(page.saturating_mul(count)))
            }
            key!(Home) => self.select(0),
            key!(End) => self.select(last),
            key!('G') => {
                if let Some(line) = explicit_count {
                    self.select(line - 1)
                }
            }
            key!('g') => {
                self.pending_goto = true;
                editor.autoinfo = Some(Info::new(
                    "Goto",
                    &[("g", "First entry, or entry <n>"), ("e", "Last entry")],
                ));
            }
            key!('h') | key!(Left) => {
                if let Some(row) = self.rows.get(self.selected) {
                    if self.is_expanded(row) {
                        self.collapse(self.selected);
                    } else if let Some(parent) = self.rows[..self.selected]
                        .iter()
                        .rposition(|above| above.depth < row.depth)
                    {
                        self.select(parent);
                    }
                }
            }
            key!('l') | key!(Right) => match self.rows.get(self.selected) {
                Some(row) if self.is_expanded(row) => {
                    let depth = row.depth;
                    let child = self.selected + 1;
                    if self.rows.get(child).is_some_and(|row| row.depth > depth) {
                        self.select(child);
                    }
                }
                Some(row) if row.is_dir => self.expand_selected(editor),
                _ => return self.activate(editor),
            },
            key!(Enter) => return self.activate(editor),
            ctrl!('s') => return self.open_split(Action::HorizontalSplit),
            ctrl!('v') => return self.open_split(Action::VerticalSplit),
            key!('R') => match self.refresh(editor) {
                Ok(()) => editor.set_status("File tree refreshed"),
                Err(err) => editor.set_error(format!("Unable to refresh the file tree: {err}")),
            },
            key!('/') => {
                self.search = Some(Search {
                    prompt: Prompt::new("search:".into(), None, |_, _| Vec::new(), |_, _, _| ()),
                    origin: self.selected,
                });
            }
            key!('n') | key!('N') => match &self.last_search {
                Some(regex) => {
                    let forward = key == key!('n');
                    let mut target = Some(self.selected);
                    for _ in 0..count.min(self.rows.len()) {
                        target = target.and_then(|from| self.find(regex, from, forward, editor));
                    }
                    match target {
                        Some(index) => self.select(index),
                        None => editor.set_error("No more matches"),
                    }
                }
                None => editor.set_error("No previous search in the file tree"),
            },
            key!(Esc) => return Outcome::Unfocus,
            _ => return Outcome::Unhandled,
        }
        Outcome::Handled
    }

    /// The next listed entry after `from` whose name matches.
    fn find(&self, regex: &Regex, from: usize, forward: bool, editor: &Editor) -> Option<usize> {
        let wrap = editor.config().search.wrap_around;
        let is_match = |index: &usize| regex.is_match(&self.rows[*index].label);
        let len = self.rows.len();
        if len == 0 {
            return None;
        }
        if forward {
            let wrapped = if wrap { 0..from + 1 } else { 0..0 };
            (from + 1..len).chain(wrapped).find(is_match)
        } else {
            let wrapped = if wrap { from..len } else { 0..0 };
            (0..from).rev().chain(wrapped.rev()).find(is_match)
        }
    }

    /// Passes a key or pasted text to the search prompt.
    pub fn handle_search_event(&mut self, event: &Event, cx: &mut Context) {
        let Some(mut search) = self.search.take() else {
            return;
        };
        let accept = match event {
            Event::Key(key!(Esc) | ctrl!('c')) => {
                self.select(search.origin);
                return;
            }
            Event::Key(key!(Enter)) => true,
            _ => {
                search.prompt.handle_event(event, cx);
                false
            }
        };

        let pattern = search.prompt.line();
        let smart_case = cx.editor.config().search.smart_case;
        let regex = if pattern.is_empty() {
            // like in the editor, an empty search repeats the last one
            self.last_search.clone().filter(|_| accept).map(Ok)
        } else {
            let case_insensitive = smart_case && !pattern.chars().any(char::is_uppercase);
            Some(
                RegexBuilder::new(pattern)
                    .case_insensitive(case_insensitive)
                    .build(),
            )
        };
        let found = match &regex {
            Some(Ok(regex)) => self.find(regex, search.origin, true, cx.editor),
            _ => None,
        };
        self.select(found.unwrap_or(search.origin));

        if !accept {
            self.search = Some(search);
            return;
        }
        match regex {
            Some(Ok(regex)) => {
                if found.is_none() {
                    cx.editor.set_error("No matches in the open directories");
                }
                self.last_search = Some(regex);
            }
            Some(Err(err)) => cx.editor.set_error(format!("Invalid regex: {err}")),
            None => (),
        }
    }

    /// Whether the pane covers a position of the screen.
    pub fn contains(&self, column: u16, row: u16) -> bool {
        self.visible
            && (self.area.left()..self.area.right()).contains(&column)
            && (self.area.top()..self.area.bottom()).contains(&row)
    }

    /// Starts a click in the pane. Selects the entry under the mouse and activates it.
    pub fn click(&mut self, column: u16, row: u16, editor: &mut Editor) -> Outcome {
        self.mouse_down = true;
        let index = self.offset + row.saturating_sub(self.list.y) as usize;
        if (self.list.left()..self.list.right()).contains(&column)
            && (self.list.top()..self.list.bottom()).contains(&row)
            && index < self.rows.len()
        {
            self.select(index);
            return self.activate(editor);
        }
        Outcome::Handled
    }

    /// Whether the mouse button is held since a click in the pane.
    pub fn is_mouse_down(&self) -> bool {
        self.mouse_down
    }

    pub fn release_mouse(&mut self) {
        self.mouse_down = false;
    }

    /// Scrolls the entries. The selection stays on the screen, like the cursor in the editor.
    pub fn scroll(&mut self, lines: usize, down: bool) {
        let height = self.list.height as usize;
        self.offset = if down {
            (self.offset.saturating_add(lines)).min(self.rows.len().saturating_sub(height))
        } else {
            self.offset.saturating_sub(lines)
        };
        let bottom = (self.offset + height).saturating_sub(1).max(self.offset);
        self.select(self.selected.clamp(self.offset, bottom));
    }

    /// Takes the pane's columns from `area`, and returns what is left to the editor.
    pub fn layout(&mut self, area: Rect, editor: &Editor) -> Rect {
        self.area = Rect::default();
        self.list = Rect::default();
        if !self.visible {
            return area;
        }
        let config = editor.config();
        let Some((pane, rest)) = split_area(area, &config.file_tree) else {
            // The pane comes back when there is room. Until then no keys should go to it.
            self.unfocus();
            return area;
        };
        self.area = pane;
        let inner = match config.file_tree.position {
            FileTreePosition::Left => pane.clip_right(1),
            FileTreePosition::Right => pane.clip_left(1),
        };
        // -1 for the title
        self.list = inner.clip_bottom(1);

        if self.config != config.file_explorer {
            if let Err(err) = self.refresh(editor) {
                log::error!("unable to refresh the file tree: {err}");
            }
        }

        let height = self.list.height as usize;
        if self.selected < self.offset {
            self.offset = self.selected;
        } else if self.selected >= self.offset + height {
            self.offset = self.selected + 1 - height;
        }
        self.offset = self.offset.min(self.rows.len().saturating_sub(height));
        rest
    }

    /// Draws the pane where [`Self::layout`] put it.
    pub fn render(&self, surface: &mut Surface, editor: &Editor) {
        if self.area.area() == 0 {
            return;
        }
        let theme = &editor.theme;
        let text_style = theme.get("ui.text");
        let directory_style = text_style.patch(theme.get("ui.text.directory"));
        let (selected_style, title_style) = if self.is_focused() {
            (theme.get("ui.menu.selected"), theme.get("ui.statusline"))
        } else {
            (
                theme
                    .try_get("ui.cursorline.primary")
                    .unwrap_or_else(|| theme.get("ui.text.focus")),
                theme.get("ui.statusline.inactive"),
            )
        };

        let border_x = if self.list.x == self.area.x {
            self.area.right() - 1
        } else {
            self.area.x
        };
        let border_style = theme.get("ui.window");
        for y in self.area.top()..self.area.bottom() {
            surface[(border_x, y)]
                .set_symbol(tui::symbols::line::VERTICAL)
                .set_style(border_style);
        }

        let width = self.list.width as usize;
        let rows = self.rows.iter().enumerate().skip(self.offset);
        for (y, (index, row)) in (self.list.top()..self.list.bottom()).zip(rows) {
            let mut style = if row.is_dir {
                directory_style
            } else {
                text_style
            };
            if index == self.selected {
                style = style.patch(selected_style);
                surface.set_style(
                    Rect::new(self.list.x, y, self.list.width, 1),
                    selected_style,
                );
            }
            let marker = match (row.is_dir, self.is_expanded(row)) {
                (true, true) => "▾ ",
                (true, false) => "▸ ",
                (false, _) => "  ",
            };
            // Deep entries keep half of the pane for their name.
            let indent = (row.depth * 2).min(width / 2);
            let x = self.list.x + indent as u16;
            let (x, _) = surface.set_stringn(x, y, marker, width - indent, style);
            let used = (x - self.list.x) as usize;
            surface.set_string_truncated(x, y, &row.label, width - used, |_| style, true, false);
        }

        let title_area = Rect::new(self.list.x, self.list.bottom(), self.list.width, 1);
        surface.clear_with(title_area, title_style);
        let title = self.root.file_name().map_or_else(
            || self.root.to_string_lossy(),
            |name| name.to_string_lossy(),
        );
        let title: Cow<str> = format!(" {title}").into();
        surface.set_string_truncated(
            title_area.x,
            title_area.y,
            &title,
            width,
            |_| title_style.add_modifier(Modifier::BOLD),
            true,
            false,
        );
    }

    /// Draws the search prompt over the commandline.
    pub fn render_search(&mut self, area: Rect, surface: &mut Surface, cx: &mut Context) {
        if let Some(search) = &mut self.search {
            search.prompt.render(area, surface, cx);
        }
    }

    /// The cursor of the search prompt. The selected entry is highlighted instead of having one.
    pub fn cursor(&self, area: Rect, editor: &Editor) -> (Option<Position>, CursorKind) {
        match &self.search {
            Some(search) => search.prompt.cursor(area, editor),
            None => (None, CursorKind::Hidden),
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;

    fn tree(root: &Path) -> FileTree {
        let mut tree = FileTree {
            root: root.to_path_buf(),
            ..FileTree::default()
        };
        read_rows(root, 0, &tree.config, &mut tree.expanded, &mut tree.rows).unwrap();
        tree
    }

    fn labels(tree: &FileTree) -> Vec<(usize, &str)> {
        tree.rows
            .iter()
            .map(|row| (row.depth, row.label.as_str()))
            .collect()
    }

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for path in ["a/inner/one", "a/two", "b/only/child/leaf", "empty"] {
            std::fs::create_dir_all(dir.path().join(path).parent().unwrap()).unwrap();
        }
        std::fs::create_dir(dir.path().join("empty")).unwrap();
        for path in ["a/inner/one", "a/two", "b/only/child/leaf", "file"] {
            std::fs::write(dir.path().join(path), path).unwrap();
        }
        dir
    }

    #[test]
    fn expand_and_collapse() {
        let dir = project();
        let mut tree = tree(dir.path());
        let closed = [(0, "a"), (0, "b/only/child"), (0, "empty"), (0, "file")]
            .map(|(depth, label)| (depth, label.replace('/', std::path::MAIN_SEPARATOR_STR)));
        let closed: Vec<_> = closed.iter().map(|(d, l)| (*d, l.as_str())).collect();
        assert_eq!(labels(&tree), closed);

        tree.expand(2).unwrap();
        assert_eq!(labels(&tree), closed, "an empty directory adds nothing");

        tree.expand(0).unwrap();
        tree.expand(1).unwrap();
        assert_eq!(
            labels(&tree)[..4],
            [(0, "a"), (1, "inner"), (2, "one"), (1, "two")]
        );

        // closing a directory hides everything below it, and opening it again restores that
        tree.collapse(0);
        assert_eq!(labels(&tree), closed);
        tree.expand(0).unwrap();
        assert_eq!(labels(&tree)[2], (2, "one"));
    }

    #[test]
    fn reveal_opens_parents() {
        let dir = project();
        let mut tree = tree(dir.path());
        for path in ["a/inner/one", "b/only/child/leaf", "file"] {
            let path = dir.path().join(path);
            tree.reveal(&path);
            assert_eq!(tree.rows[tree.selected].path, path);
        }
        // not in the tree
        let selected = tree.selected;
        tree.reveal(Path::new("/nonexistent"));
        assert_eq!(tree.selected, selected);
    }

    #[test]
    fn directory_that_cannot_be_read() {
        let dir = project();
        let mut tree = tree(dir.path());
        std::fs::remove_dir(dir.path().join("empty")).unwrap();
        assert!(tree.expand(2).is_err());
        assert!(!tree.is_expanded(&tree.rows[2]));
    }

    #[test]
    fn scroll_keeps_selection_visible() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..20 {
            std::fs::write(dir.path().join(format!("{i:02}")), "").unwrap();
        }
        let mut tree = tree(dir.path());
        tree.list = Rect::new(0, 0, 10, 5);
        tree.scroll(3, true);
        assert_eq!((tree.offset, tree.selected), (3, 3));
        tree.scroll(100, true);
        assert_eq!((tree.offset, tree.selected), (15, 15));
        tree.select(19);
        tree.scroll(3, false);
        assert_eq!((tree.offset, tree.selected), (12, 16));

        // a list without rows or height
        tree.rows.clear();
        tree.list = Rect::default();
        tree.scroll(3, true);
        assert_eq!((tree.offset, tree.selected), (0, 0));
    }

    #[test]
    fn split_area_leaves_room_for_the_editor() {
        let config = |position, width| FileTreeConfig { position, width };
        let area = Rect::new(0, 1, 100, 10);
        assert_eq!(
            split_area(area, &config(FileTreePosition::Left, 30)),
            Some((Rect::new(0, 1, 30, 10), Rect::new(30, 1, 70, 10)))
        );
        assert_eq!(
            split_area(area, &config(FileTreePosition::Right, 30)),
            Some((Rect::new(70, 1, 30, 10), Rect::new(0, 1, 70, 10)))
        );
        // out of range widths
        for (width, expected) in [(0, MIN_PANE_WIDTH), (u16::MAX, 100 - MIN_EDITOR_WIDTH)] {
            let (pane, _) = split_area(area, &config(FileTreePosition::Left, width)).unwrap();
            assert_eq!(pane.width, expected);
        }
        // too small
        for (width, height) in [(29, 10), (100, 1), (0, 0)] {
            let area = Rect::new(0, 0, width, height);
            assert_eq!(split_area(area, &FileTreeConfig::default()), None);
        }
    }
}
