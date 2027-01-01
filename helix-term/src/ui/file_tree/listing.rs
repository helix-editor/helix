//! The text of the file tree, and what edits to it mean.
//!
//! Each line of the listing names an entry, and is indented below the directory that it's in. To
//! tell a renamed entry from one that was deleted and another that was created, every line is
//! traced back to the entry that it was listed for. That is done for each revision in the history
//! of the document, so undo and redo lead back to what was known about a revision.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io,
    ops::Range,
    path::{Component, Path, PathBuf},
    rc::Rc,
};

use helix_core::{ChangeSet, Operation, Rope, RopeSlice};
use helix_view::editor::FileExplorerConfig;

use crate::ui::directory_entries;

const INDENT: usize = 2;
/// Stands for what can't be part of a name in the listing.
const REPLACEMENT: char = '\u{fffd}';

type EntryId = usize;

/// Something that exists on the disk and is or was listed.
#[derive(Debug)]
struct Entry {
    path: PathBuf,
    /// The name as it's listed, without the slash of a directory.
    label: String,
    is_dir: bool,
}

/// What is known about a revision of the document.
#[derive(Debug, Clone, Default)]
struct State {
    text: Rope,
    /// The entry that each line was listed for, or is a copy of.
    lines: Vec<Option<EntryId>>,
    /// The entries that have to be on a line. They were deleted if they aren't.
    listed: BTreeSet<EntryId>,
    /// The directories whose entries are listed.
    expanded: HashSet<EntryId>,
    /// The latest text of the line of each listed entry.
    names: HashMap<EntryId, String>,
}

/// A change that an edit of the listing asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    Delete {
        path: PathBuf,
        is_dir: bool,
    },
    Move {
        from: PathBuf,
        to: PathBuf,
        is_dir: bool,
    },
    Copy {
        from: PathBuf,
        to: PathBuf,
        is_dir: bool,
    },
    Create {
        path: PathBuf,
        is_dir: bool,
    },
}

impl Op {
    /// The path that exists before the change.
    pub fn source(&self) -> Option<&Path> {
        match self {
            Op::Delete { path, .. } => Some(path),
            Op::Move { from, .. } | Op::Copy { from, .. } => Some(from),
            Op::Create { .. } => None,
        }
    }

    /// The path that exists after the change.
    pub fn target(&self) -> Option<&Path> {
        match self {
            Op::Delete { .. } => None,
            Op::Move { to, .. } | Op::Copy { to, .. } => Some(to),
            Op::Create { path, .. } => Some(path),
        }
    }

    pub fn is_dir(&self) -> bool {
        match *self {
            Op::Delete { is_dir, .. }
            | Op::Move { is_dir, .. }
            | Op::Copy { is_dir, .. }
            | Op::Create { is_dir, .. } => is_dir,
        }
    }
}

/// Where a path is after the changes. Returns `None` if it's deleted.
pub fn map_path(ops: &[Op], path: &Path) -> Option<PathBuf> {
    for ancestor in path.ancestors() {
        for op in ops {
            match op {
                Op::Move { from, to, .. } if from == ancestor => {
                    let rest = path.strip_prefix(from).unwrap();
                    // joining an empty path would add a slash
                    return Some(if rest.as_os_str().is_empty() {
                        to.clone()
                    } else {
                        to.join(rest)
                    });
                }
                Op::Delete { path, .. } if path == ancestor => return None,
                _ => (),
            }
        }
    }
    Some(path.to_path_buf())
}

/// A line that can't be understood.
#[derive(Debug, PartialEq, Eq)]
pub struct InvalidLine {
    pub line: usize,
    pub message: String,
}

/// What a line of the listing stands for.
#[derive(Debug)]
struct Target {
    line: usize,
    entry: Option<EntryId>,
    /// The index of the target of the directory above.
    parent: Option<usize>,
    path: PathBuf,
    is_dir: bool,
    /// Whether the line has the name that the entry was listed with.
    is_name_unchanged: bool,
}

/// A change to the text that opens or closes a directory.
pub struct Toggle {
    /// The lines that are replaced.
    pub lines: Range<usize>,
    pub text: String,
    state: State,
}

pub enum Selected<'a> {
    Nothing,
    /// The line isn't on the disk yet.
    New,
    Directory,
    File(&'a Path),
}

pub struct Listing {
    root: PathBuf,
    config: FileExplorerConfig,
    entries: Vec<Entry>,
    revisions: HashMap<usize, Rc<State>>,
    /// The directories to list the entries of when the directory above is opened.
    open: HashSet<PathBuf>,
}

/// The name as it's shown. Characters that would break a line or the indentation are replaced.
fn label(name: &str) -> String {
    let is_line_break = |c: char| matches!(c, '\u{2028}' | '\u{2029}');
    let mut label: String = name
        .chars()
        .map(|c| match c {
            c if c.is_control() || is_line_break(c) => REPLACEMENT,
            c => c,
        })
        .collect();
    if label.starts_with(char::is_whitespace) {
        let rest = label.trim_start();
        let spaces = label.chars().count() - rest.chars().count();
        label = REPLACEMENT.to_string().repeat(spaces) + rest;
    }
    if label.ends_with(char::is_whitespace) {
        let rest = label.trim_end();
        let spaces = label.chars().count() - rest.chars().count();
        label = format!("{rest}{}", REPLACEMENT.to_string().repeat(spaces));
    }
    label
}

/// The indentation and the text of a line, unless it's blank.
fn split_line(line: RopeSlice) -> Option<(usize, String)> {
    let line = line.to_string();
    let text = line.trim();
    let indent = line.chars().take_while(|c| c.is_whitespace()).count();
    (!text.is_empty()).then(|| (indent, text.to_string()))
}

impl State {
    /// The text of each line, with the indentation. Blank lines are `None`.
    fn split_lines(text: &Rope) -> Vec<Option<(usize, String)>> {
        text.lines().map(split_line).collect()
    }

    /// Traces the lines through a change. `yanked` are the entries on the lines that were yanked
    /// last, with their text. `is_typed` is whether the change was made in insert mode, where a
    /// line with the name of another entry isn't a copy of it.
    fn step(
        &self,
        entries: &[Entry],
        changes: &ChangeSet,
        text: Rope,
        yanked: &[(EntryId, String)],
        is_typed: bool,
    ) -> Self {
        let old_lines = Self::split_lines(&self.text);
        let new_lines = Self::split_lines(&text);

        // Where the characters of each name went, and where the line breaks went.
        let mut votes: BTreeMap<(usize, usize), usize> = BTreeMap::new();
        let mut breaks: HashMap<usize, usize> = HashMap::new();
        let (mut old_pos, mut new_pos) = (0, 0);
        for operation in changes.changes() {
            match operation {
                Operation::Retain(len) => {
                    let len = (*len).min(self.text.len_chars().saturating_sub(old_pos));
                    if len > 0 {
                        let mut old_line = self.text.char_to_line(old_pos);
                        let mut new_line = text.char_to_line(new_pos);
                        for c in self.text.slice(old_pos..old_pos + len).chars() {
                            if c == '\n' {
                                breaks.insert(old_line, new_line);
                                old_line += 1;
                                new_line += 1;
                            } else if !c.is_whitespace() {
                                *votes.entry((old_line, new_line)).or_default() += 1;
                            }
                        }
                    }
                    old_pos += len;
                    new_pos += len;
                }
                Operation::Delete(len) => old_pos += len,
                Operation::Insert(inserted) => new_pos += inserted.chars().count(),
            }
        }

        let mut lines: Vec<Option<EntryId>> = vec![None; new_lines.len()];
        // The old line that each new line continues, and the other way around.
        let mut continues: Vec<Option<usize>> = vec![None; new_lines.len()];
        let mut continued: Vec<bool> = vec![false; old_lines.len()];
        let mut assign = |old: usize, new: usize| {
            if old_lines[old].is_some()
                && new_lines[new].is_some()
                && !continued[old]
                && continues[new].is_none()
            {
                continued[old] = true;
                continues[new] = Some(old);
            }
        };

        // A line goes where most of its name went.
        let mut votes: Vec<_> = votes.into_iter().collect();
        votes.sort_by_key(|&(_, count)| std::cmp::Reverse(count));
        for ((old, new), _) in votes {
            assign(old, new);
        }
        // If the whole name was replaced, the line break is still there.
        let mut breaks: Vec<_> = breaks.into_iter().collect();
        breaks.sort_unstable();
        for (old, new) in breaks {
            assign(old, new);
        }
        for (new, old) in continues.iter().enumerate() {
            lines[new] = old.and_then(|old| self.lines[old]);
        }
        // Lines that were new before stay new, whatever their name is.
        let is_open = |new: usize| continues[new].is_none() && new_lines[new].is_some();

        // A line that appears with the text of a missing entry is that entry, which was cut and
        // pasted. If the entry isn't missing, but it was yanked, the line is a copy.
        let mut present: HashSet<EntryId> = lines.iter().flatten().copied().collect();
        let removed: HashSet<EntryId> = self
            .lines
            .iter()
            .flatten()
            .copied()
            .filter(|id| !present.contains(id))
            .collect();
        let mut pasted: HashMap<EntryId, usize> = HashMap::new();
        let mut above: Vec<(usize, usize)> = Vec::new();
        for new in 0..new_lines.len() {
            let Some((indent, name)) = &new_lines[new] else {
                continue;
            };
            while above.last().is_some_and(|(other, _)| other >= indent) {
                above.pop();
            }
            if is_open(new) {
                let parent_path = match above.last() {
                    Some(&(_, line)) => lines[line].map(|id| entries[id].path.as_path()),
                    None => None,
                };
                let missing = self
                    .listed
                    .iter()
                    .copied()
                    .filter(|id| !present.contains(id) && self.names.get(id) == Some(name))
                    .min_by_key(|id| {
                        let is_yanked = yanked.iter().any(|(yanked, _)| yanked == id);
                        let is_same_parent = entries[*id].path.parent() == parent_path;
                        (!removed.contains(id), !is_yanked, !is_same_parent)
                    });
                let id = missing.or_else(|| {
                    if is_typed {
                        return None;
                    }
                    yanked
                        .iter()
                        .filter(|(_, text)| text == name)
                        .map(|(id, _)| *id)
                        .min_by_key(|id| pasted.get(id).copied().unwrap_or_default())
                });
                if let Some(id) = id {
                    lines[new] = Some(id);
                    present.insert(id);
                    *pasted.entry(id).or_default() += 1;
                }
            }
            above.push((*indent, new));
        }

        // Lines that were replaced by as many others were renamed. They are in the same place if
        // they follow the same line.
        let is_lost = |id: EntryId| {
            // one of several copies can be replaced too
            let count = |lines: &[Option<EntryId>]| {
                lines.iter().filter(|&&other| other == Some(id)).count()
            };
            count(&self.lines) > count(&lines)
        };
        let mut replaced: BTreeMap<Option<usize>, (Vec<EntryId>, Vec<usize>)> = BTreeMap::new();
        let mut previous = None;
        for (old, id) in self.lines.iter().enumerate() {
            if continued[old] {
                previous = Some(old);
            } else if let Some(id) = id.filter(|&id| is_lost(id)) {
                replaced.entry(previous).or_default().0.push(id);
            }
        }
        let mut previous = None;
        for new in 0..new_lines.len() {
            if continues[new].is_some() {
                previous = continues[new];
            } else if is_open(new) && lines[new].is_none() {
                replaced.entry(previous).or_default().1.push(new);
            }
        }
        for (ids, new) in replaced.into_values() {
            if ids.len() == new.len() {
                for (id, new) in ids.into_iter().zip(new) {
                    let is_dir = new_lines[new].as_ref().unwrap().1.ends_with('/');
                    if entries[id].is_dir == is_dir {
                        lines[new] = Some(id);
                    }
                }
            }
        }

        let mut names = self.names.clone();
        for (id, line) in lines.iter().zip(&new_lines) {
            if let (Some(id), Some((_, name))) = (id, line) {
                names.insert(*id, name.clone());
            }
        }
        Self {
            text,
            lines,
            listed: self.listed.clone(),
            expanded: self.expanded.clone(),
            names,
        }
    }
}

impl Listing {
    /// Lists `root` with the directories in `open`. The result has the text for the document.
    pub fn read(
        root: PathBuf,
        config: &FileExplorerConfig,
        open: HashSet<PathBuf>,
    ) -> io::Result<(Self, String)> {
        let mut listing = Self {
            root,
            config: FileExplorerConfig {
                // a line that stands for several directories couldn't be edited
                flatten_dirs: false,
                ..config.clone()
            },
            entries: Vec::new(),
            revisions: HashMap::new(),
            open,
        };
        let mut state = State::default();
        let mut text = String::new();
        let root = listing.root.clone();
        listing.read_directory(&root, 0, &mut state, &mut text)?;
        if text.is_empty() {
            text.push('\n');
        }
        // the empty line at the end
        state.lines.push(None);
        state.text = text.as_str().into();
        state.lines.resize(state.text.len_lines(), None);
        listing.revisions.insert(usize::MAX, Rc::new(state));
        Ok((listing, text))
    }

    /// Sets the revision of the document that has the text that was just read.
    pub fn set_initial_revision(&mut self, revision: usize) {
        if let Some(state) = self.revisions.remove(&usize::MAX) {
            self.revisions.insert(revision, state);
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The directories that are open in a revision, and those that are open inside of a closed one.
    pub fn open_directories(&self, revision: usize) -> HashSet<PathBuf> {
        let mut open = self.open.clone();
        if let Some(state) = self.revisions.get(&revision) {
            for &id in state.listed.iter().filter(|&&id| self.entries[id].is_dir) {
                let path = &self.entries[id].path;
                if state.expanded.contains(&id) {
                    open.insert(path.clone());
                } else {
                    open.remove(path);
                }
            }
        }
        open
    }

    /// Whether a listing that was just read has the same entries on the same lines.
    pub fn is_same(&self, revision: usize, new: &Self) -> bool {
        let (Some(old), Some(other)) = (
            self.revisions.get(&revision),
            new.revisions.get(&usize::MAX),
        ) else {
            return false;
        };
        let paths = |listing: &'_ Self, state: &State| -> Vec<Option<PathBuf>> {
            let path = |id: &Option<EntryId>| id.map(|id| listing.entries[id].path.clone());
            state.lines.iter().map(path).collect()
        };
        self.config == new.config && old.text == other.text
            // a deleted entry isn't on any line
            && old.listed.len() == other.listed.len() && paths(self, old) == paths(new, other)
    }

    pub fn is_known(&self, revision: usize) -> bool {
        self.revisions.contains_key(&revision)
    }

    /// Appends the entries of `dir`, and of the open directories in it, to a state without any
    /// lines after them.
    fn read_directory(
        &mut self,
        dir: &Path,
        depth: usize,
        state: &mut State,
        text: &mut String,
    ) -> io::Result<()> {
        // The directory walker skips what it can't read, which would look like an empty directory.
        std::fs::read_dir(dir)?;

        for (path, is_dir) in directory_entries(dir, &self.config) {
            let Some(name) = path.file_name() else {
                continue;
            };
            let id = self.entries.len();
            let label = label(&name.to_string_lossy());
            let line = format!("{label}{}", if is_dir { "/" } else { "" });
            text.push_str(&" ".repeat(depth * INDENT));
            text.push_str(&line);
            text.push('\n');
            self.entries.push(Entry {
                path: path.clone(),
                label,
                is_dir,
            });
            state.lines.push(Some(id));
            state.listed.insert(id);
            state.names.insert(id, line);
            if is_dir && self.open.contains(&path) {
                if self.read_directory(&path, depth + 1, state, text).is_ok() {
                    state.expanded.insert(id);
                } else {
                    self.open.remove(&path);
                }
            }
        }
        Ok(())
    }

    /// Learns about a revision from the one that it's based on.
    pub fn add_revision(
        &mut self,
        revision: usize,
        parent: usize,
        changes: &ChangeSet,
        yanked: &[(usize, String)],
        is_typed: bool,
    ) {
        let Some(state) = self.revisions.get(&parent) else {
            return;
        };
        let mut text = state.text.clone();
        if !changes.apply(&mut text) {
            log::error!("the file tree doesn't match its document");
            return;
        }
        let state = state.step(&self.entries, changes, text, yanked, is_typed);
        self.revisions.insert(revision, Rc::new(state));
    }

    /// The entries on some lines, to recognize them when they are pasted.
    pub fn yank(
        &self,
        revision: usize,
        lines: impl Iterator<Item = usize>,
    ) -> Vec<(usize, String)> {
        let Some(state) = self.revisions.get(&revision) else {
            return Vec::new();
        };
        lines
            .filter_map(|line| {
                let id = (*state.lines.get(line)?)?;
                Some((id, state.names.get(&id)?.clone()))
            })
            .collect()
    }

    pub fn selected(&self, revision: usize, line: usize) -> Selected<'_> {
        let Some(state) = self.revisions.get(&revision) else {
            return Selected::Nothing;
        };
        match state.lines.get(line) {
            Some(Some(id)) if self.entries[*id].is_dir => Selected::Directory,
            Some(Some(id)) => Selected::File(&self.entries[*id].path),
            _ if state.text.get_line(line).and_then(split_line).is_some() => Selected::New,
            _ => Selected::Nothing,
        }
    }

    /// The line to open or select to get to `path`, and whether it's the entry itself.
    pub fn find(&self, revision: usize, path: &Path) -> Option<(usize, bool)> {
        let state = self.revisions.get(&revision)?;
        state
            .lines
            .iter()
            .enumerate()
            .filter_map(|(line, id)| Some((line, &self.entries[(*id)?])))
            .filter(|(_, entry)| path.starts_with(&entry.path))
            .max_by_key(|(_, entry)| entry.path.components().count())
            .map(|(line, entry)| (line, entry.path == path))
    }

    pub fn is_expanded(&self, revision: usize, line: usize) -> bool {
        self.revisions.get(&revision).is_some_and(
            |state| matches!(state.lines.get(line), Some(Some(id)) if state.expanded.contains(id)),
        )
    }

    /// Opens or closes the directory on a line. Only the listing of that directory has to be
    /// unchanged to close it.
    pub fn toggle(&mut self, revision: usize, line: usize) -> Result<Toggle, String> {
        let state = self.revisions.get(&revision).ok_or("No file tree")?.clone();
        let id = state
            .lines
            .get(line)
            .copied()
            .flatten()
            .ok_or("Not a directory")?;
        let name = state.names[&id].clone();
        if !state.listed.contains(&id)
            || state
                .lines
                .iter()
                .filter(|&&other| other == Some(id))
                .count()
                > 1
        {
            return Err(format!("{name} has a copy that isn't on the disk yet"));
        }

        let lines = State::split_lines(&state.text);
        let (indent, _) = lines[line].clone().ok_or("Not a directory")?;
        let path = self.entries[id].path.clone();
        let mut new_state = State::clone(&state);

        if !state.expanded.contains(&id) {
            self.open.insert(path.clone());
            let mut children = State::default();
            let mut text = String::new();
            let depth = indent / INDENT + 1;
            if let Err(err) = self.read_directory(&path, depth, &mut children, &mut text) {
                self.open.remove(&path);
                return Err(format!("Unable to read {name}: {err}"));
            }
            new_state.lines.splice(line + 1..line + 1, children.lines);
            new_state.listed.extend(children.listed);
            new_state.names.extend(children.names);
            new_state.expanded.extend(children.expanded);
            new_state.expanded.insert(id);
            return Ok(Toggle {
                lines: line + 1..line + 1,
                text,
                state: new_state,
            });
        }

        let end = (line + 1..lines.len())
            .find(|&other| !matches!(&lines[other], Some((other, _)) if *other > indent))
            .unwrap_or(lines.len());
        let below: HashSet<EntryId> = state
            .listed
            .iter()
            .copied()
            .filter(|&other| other != id && self.entries[other].path.starts_with(&path))
            .collect();
        let block: HashSet<EntryId> = state.lines[line + 1..end]
            .iter()
            .flatten()
            .copied()
            .collect();
        let targets = self.targets(&state).map_err(|err| err.message)?;
        let is_unchanged = block == below
            && block.len() == end - line - 1
            && targets
                .iter()
                .filter(|target| (line + 1..end).contains(&target.line))
                .all(|target| {
                    let parent = target.parent.and_then(|parent| targets[parent].entry);
                    target.is_name_unchanged
                        && target.entry.map(|id| self.entries[id].path.parent())
                            == parent.map(|id| Some(self.entries[id].path.as_path()))
                })
            // nothing below was pasted elsewhere
            && !state
                .lines
                .iter()
                .enumerate()
                .any(|(other, id)| {
                    !(line + 1..end).contains(&other) && id.is_some_and(|id| below.contains(&id))
                });
        if !is_unchanged {
            return Err(format!(
                "{name} has changes that aren't applied yet, so it can't be closed"
            ));
        }
        self.open.remove(&path);
        new_state.lines.drain(line + 1..end);
        for other in &below {
            new_state.listed.remove(other);
            new_state.expanded.remove(other);
            new_state.names.remove(other);
        }
        new_state.expanded.remove(&id);
        Ok(Toggle {
            lines: line + 1..end,
            text: String::new(),
            state: new_state,
        })
    }

    /// Records the revision that a toggle resulted in.
    pub fn add_toggle(&mut self, revision: usize, toggle: Toggle, text: &Rope) {
        let mut state = toggle.state;
        state.text = text.clone();
        state.lines.resize(text.len_lines(), None);
        self.revisions.insert(revision, Rc::new(state));
    }

    /// Checks each line and finds the path that it stands for.
    fn targets(&self, state: &State) -> Result<Vec<Target>, InvalidLine> {
        let mut targets: Vec<Target> = Vec::new();
        // the indentation and the target of the directories above
        let mut above: Vec<(usize, usize)> = Vec::new();

        for (line, content) in State::split_lines(&state.text).into_iter().enumerate() {
            let Some((indent, text)) = content else {
                continue;
            };
            let invalid = |message: String| InvalidLine { line, message };
            while above.last().is_some_and(|&(other, _)| other >= indent) {
                above.pop();
            }
            let parent = above.last().map(|&(_, target)| target);
            let directory = match parent {
                Some(parent) => {
                    let parent: &mut Target = &mut targets[parent];
                    if !parent.is_dir {
                        if parent.entry.is_some() {
                            let name = parent.path.file_name().unwrap_or_default();
                            return Err(invalid(format!(
                                "{text} is indented below {}, which isn't a directory",
                                name.to_string_lossy()
                            )));
                        }
                        // a new entry with others below it
                        parent.is_dir = true;
                    }
                    parent.path.clone()
                }
                None if indent > 0 => {
                    return Err(invalid(format!(
                        "{text} is indented, but there is no directory above it"
                    )))
                }
                None => self.root.clone(),
            };

            let entry = state.lines[line];
            let name = text.strip_suffix('/').unwrap_or(&text);
            let has_slash = name.len() < text.len();
            let unchanged = entry
                .map(|id| &self.entries[id])
                .filter(|entry| entry.label == name && (entry.is_dir || !has_slash));
            let after_slash = entry
                .map(|id| &self.entries[id])
                .filter(|entry| entry.is_dir)
                .and_then(|entry| text.strip_prefix(&entry.label)?.strip_prefix('/'));
            if after_slash.is_some_and(|rest| !rest.is_empty()) {
                return Err(invalid(format!(
                    "{text}: the name of a directory ends at the slash"
                )));
            }
            let path = match unchanged.and_then(|entry| entry.path.file_name()) {
                // the name on the disk can differ from the label
                Some(name) => directory.join(name),
                None => {
                    if name.contains(REPLACEMENT) {
                        return Err(invalid(format!(
                            "{name} has characters that can't be edited here"
                        )));
                    }
                    let mut path = directory;
                    for part in name.split('/') {
                        let mut components = Path::new(part).components();
                        match (components.next(), components.next()) {
                            (Some(Component::Normal(only)), None) if only == part => {
                                path.push(part)
                            }
                            _ => return Err(invalid(format!("{text} isn't a valid name"))),
                        }
                    }
                    path
                }
            };
            let is_dir = match entry {
                Some(id) if has_slash && !self.entries[id].is_dir => {
                    return Err(invalid(format!("{name} is a file, not a directory")))
                }
                Some(id) => self.entries[id].is_dir,
                None => has_slash,
            };
            above.push((indent, targets.len()));
            targets.push(Target {
                line,
                entry,
                parent,
                path,
                is_dir,
                is_name_unchanged: unchanged.is_some(),
            });
        }

        let mut paths = HashSet::new();
        for target in &targets {
            if !paths.insert(&target.path) {
                return Err(InvalidLine {
                    line: target.line,
                    message: format!("{} is listed twice", self.relative(&target.path)),
                });
            }
        }
        Ok(targets)
    }

    /// A path for messages.
    pub fn relative(&self, path: &Path) -> String {
        let path = path.strip_prefix(&self.root).unwrap_or(path);
        label(&path.to_string_lossy())
    }

    /// The path that the entry on a line has once the changes are applied.
    pub fn path_on_line(&self, revision: usize, line: usize) -> Option<PathBuf> {
        let state = self.revisions.get(&revision)?;
        let targets = self.targets(state).ok()?;
        let target = targets.into_iter().find(|target| target.line == line)?;
        Some(target.path)
    }

    /// The changes that lead from the disk to a revision, with the deletions first.
    pub fn diff(&self, revision: usize) -> Result<Vec<Op>, InvalidLine> {
        let Some(state) = self.revisions.get(&revision) else {
            return Err(InvalidLine {
                line: 0,
                message: "The changes to the file tree can't be followed".into(),
            });
        };
        let targets = self.targets(state)?;

        let mut occurrences: BTreeMap<EntryId, Vec<usize>> = BTreeMap::new();
        for (index, target) in targets.iter().enumerate() {
            if let Some(id) = target.entry {
                occurrences.entry(id).or_default().push(index);
            }
        }
        let ids: HashMap<&Path, EntryId> = state
            .listed
            .iter()
            .map(|&id| (self.entries[id].path.as_path(), id))
            .collect();

        // Go through the entries from the top of the tree, as a directory takes its entries along.
        let mut listed: Vec<EntryId> = state.listed.iter().copied().collect();
        listed.sort_by_key(|&id| self.entries[id].path.components().count());
        // The target that each entry itself ends up as. Others with the same entry are copies.
        let mut owners: HashMap<EntryId, usize> = HashMap::new();
        // The entries that don't stay where they are, by themselves or with a directory above.
        let mut touched: HashSet<EntryId> = HashSet::new();
        let mut ops = Vec::new();

        for id in listed {
            let entry = &self.entries[id];
            let parent = entry.path.parent().and_then(|path| ids.get(path)).copied();
            let is_parent_touched = parent.is_some_and(|parent| touched.contains(&parent));
            let lines = occurrences.get(&id).map_or(&[][..], Vec::as_slice);

            let is_in_place = |&target: &usize| {
                let target = &targets[target];
                target.is_name_unchanged
                    && match parent {
                        Some(parent) => {
                            target.parent.is_some() && target.parent == owners.get(&parent).copied()
                        }
                        None => target.parent.is_none(),
                    }
            };
            let owner = lines
                .iter()
                .copied()
                .find(is_in_place)
                .or_else(|| {
                    let mut lines = lines.iter().copied();
                    lines.find(|&target| targets[target].path == entry.path)
                })
                .or_else(|| lines.first().copied());

            let Some(owner) = owner else {
                touched.insert(id);
                // it's deleted with the directory above
                if parent.is_none_or(|parent| owners.contains_key(&parent)) {
                    ops.push(Op::Delete {
                        path: entry.path.clone(),
                        is_dir: entry.is_dir,
                    });
                }
                continue;
            };
            let stays = is_in_place(&owner);
            owners.insert(id, owner);
            let to = &targets[owner].path;
            if stays {
                if is_parent_touched {
                    touched.insert(id);
                }
            } else if is_parent_touched || *to != entry.path {
                touched.insert(id);
                ops.push(Op::Move {
                    from: entry.path.clone(),
                    to: to.clone(),
                    is_dir: entry.is_dir,
                });
            }
        }

        let mut below: HashMap<usize, Vec<usize>> = HashMap::new();
        for (index, target) in targets.iter().enumerate() {
            if let Some(parent) = target.parent {
                below.entry(parent).or_default().push(index);
            }
        }
        let mut entries_in: HashMap<&Path, usize> = HashMap::new();
        for path in state
            .listed
            .iter()
            .filter_map(|&id| self.entries[id].path.parent())
        {
            *entries_in.entry(path).or_default() += 1;
        }
        // The lines that are copied along with an open directory above them.
        let mut copied: HashSet<usize> = HashSet::new();
        for (index, target) in targets.iter().enumerate() {
            match target.entry {
                Some(id) if owners.get(&id) != Some(&index) => {
                    let path = &self.entries[id].path;
                    let lines = below.get(&index).map_or(&[][..], Vec::as_slice);
                    if state.expanded.contains(&id) && !lines.is_empty() {
                        // The directory has more than what is listed, so it's copied as a whole.
                        let is_unchanged = entries_in.get(path.as_path()) == Some(&lines.len())
                            && lines.iter().all(|&line| {
                                let line = &targets[line];
                                line.is_name_unchanged
                                    && line.entry.is_some_and(|id| {
                                        self.entries[id].path.parent() == Some(path)
                                    })
                            });
                        if !is_unchanged {
                            return Err(InvalidLine {
                                line: target.line,
                                message: format!(
                                    "What is in the copy of {} can only be changed once it's on the disk",
                                    self.relative(path)
                                ),
                            });
                        }
                        copied.extend(lines);
                    }
                    if !copied.contains(&index) {
                        ops.push(Op::Copy {
                            from: path.clone(),
                            to: target.path.clone(),
                            is_dir: target.is_dir,
                        });
                    }
                }
                Some(_) => (),
                None => ops.push(Op::Create {
                    path: target.path.clone(),
                    is_dir: target.is_dir,
                }),
            }
        }
        ops.sort_by_cached_key(|op| {
            let kind = match op {
                Op::Delete { .. } => 0,
                Op::Move { .. } => 1,
                Op::Copy { .. } => 2,
                Op::Create { .. } => 3,
            };
            (kind, op.source().or(op.target()).map(Path::to_path_buf))
        });
        Ok(ops)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use helix_core::Transaction;

    /// Edits the listing of a temporary directory without an editor.
    struct Edit {
        dir: tempfile::TempDir,
        listing: Listing,
        text: Rope,
        revision: usize,
        last: usize,
        yanked: Vec<(usize, String)>,
    }

    impl Edit {
        fn new(files: &[&str], open: &[&str]) -> Self {
            let dir = tempfile::tempdir().unwrap();
            for file in files {
                let path = dir.path().join(file);
                if file.ends_with('/') {
                    std::fs::create_dir_all(path).unwrap();
                } else {
                    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                    std::fs::write(path, file).unwrap();
                }
            }
            let open = open.iter().map(|path| dir.path().join(path)).collect();
            let config = FileExplorerConfig::default();
            let (mut listing, text) =
                Listing::read(dir.path().to_path_buf(), &config, open).unwrap();
            listing.set_initial_revision(0);
            Self {
                dir,
                listing,
                text: text.as_str().into(),
                revision: 0,
                last: 0,
                yanked: Vec::new(),
            }
        }

        /// Replaces the first match after `from`, which is a prefix of a line or empty.
        fn change(&mut self, old: &str, new: &str, is_typed: bool) -> &mut Self {
            let text = self.text.to_string();
            let start = text
                .find(old)
                .unwrap_or_else(|| panic!("no {old:?} in {text:?}"));
            let start = text[..start].chars().count();
            let end = start + old.chars().count();
            // like an edit that only touches what is different
            let same = old
                .chars()
                .zip(new.chars())
                .take_while(|(a, b)| a == b)
                .count();
            let (start, new) = (start + same, &new[same..]);
            let change = (start, end, (!new.is_empty()).then(|| new.into()));
            self.apply(
                Transaction::change(&self.text, [change].into_iter()),
                is_typed,
            )
        }

        fn apply(&mut self, transaction: Transaction, is_typed: bool) -> &mut Self {
            transaction.changes().apply(&mut self.text);
            self.last += 1;
            self.listing.add_revision(
                self.last,
                self.revision,
                transaction.changes(),
                &self.yanked,
                is_typed,
            );
            self.revision = self.last;
            self
        }

        /// Puts the lines into the register. They are cut by a following change.
        fn yank(&mut self, lines: Range<usize>) -> &mut Self {
            self.yanked = self.listing.yank(self.revision, lines);
            self
        }

        fn toggle(&mut self, name: &str) -> Result<(), String> {
            let text = self.text.to_string();
            let line = text.lines().position(|line| line.trim() == name).unwrap();
            let toggle = self.listing.toggle(self.revision, line)?;
            let range = self.text.line_to_char(toggle.lines.start)
                ..self.text.line_to_char(toggle.lines.end);
            self.text.remove(range.clone());
            self.text.insert(range.start, &toggle.text);
            self.last += 1;
            self.revision = self.last;
            self.listing.add_toggle(self.last, toggle, &self.text);
            Ok(())
        }

        fn ops(&self) -> Vec<String> {
            let ops = self.listing.diff(self.revision).unwrap();
            let path = |path: &Path| self.listing.relative(path);
            ops.iter()
                .map(|op| match op {
                    Op::Delete { path: from, .. } => format!("delete {}", path(from)),
                    Op::Move { from, to, .. } => format!("move {} {}", path(from), path(to)),
                    Op::Copy { from, to, .. } => format!("copy {} {}", path(from), path(to)),
                    Op::Create { path: to, is_dir } => {
                        format!("create {}{}", path(to), if *is_dir { "/" } else { "" })
                    }
                })
                .collect()
        }

        fn error(&self) -> String {
            self.listing.diff(self.revision).unwrap_err().message
        }
    }

    const FILES: &[&str] = &["a/one", "a/two", "b/one", "x", "y", "z"];

    #[test]
    fn unchanged() {
        let edit = Edit::new(FILES, &["a"]);
        assert_eq!(edit.text, "a/\n  one\n  two\nb/\nx\ny\nz\n");
        assert!(edit.ops().is_empty());
    }

    #[test]
    fn rename() {
        // a part of the name, the whole name, and the whole line
        assert_eq!(
            Edit::new(FILES, &["a"]).change("two", "too", true).ops(),
            ["move a/two a/too"]
        );
        assert_eq!(
            Edit::new(FILES, &[]).change("y", "why", true).ops(),
            ["move y why"]
        );
        assert_eq!(
            Edit::new(FILES, &[]).change("y\n", "why\n", true).ops(),
            ["move y why"]
        );
        // several lines at once
        assert_eq!(
            Edit::new(FILES, &[]).change("x\ny\n", "1\n2\n", true).ops(),
            ["move x 1", "move y 2"]
        );
        // the entries of a directory go along
        assert_eq!(
            Edit::new(FILES, &["a"])
                .change("a/", "c/", true)
                .change("two", "2", true)
                .ops(),
            ["move a c", "move a/two c/2"]
        );
    }

    #[test]
    fn rename_with_several_cursors() {
        let mut edit = Edit::new(FILES, &[]);
        let text = edit.text.clone();
        let ends = (2..5).map(|line| {
            let end = text.line_to_char(line + 1) - 1;
            (end, end, Some(".md".into()))
        });
        edit.apply(Transaction::change(&text, ends), true);
        assert_eq!(edit.ops(), ["move x x.md", "move y y.md", "move z z.md"]);
    }

    #[test]
    fn swap_and_chain() {
        let mut edit = Edit::new(FILES, &[]);
        edit.change("x", "tmp", true)
            .change("y", "x", true)
            .change("tmp", "y", true);
        assert_eq!(edit.ops(), ["move x y", "move y x"]);
        edit.change("y\nx\nz", "y\nz\nw", true);
        assert_eq!(edit.ops(), ["move x y", "move y z", "move z w"]);
    }

    #[test]
    fn create_and_delete() {
        assert_eq!(
            Edit::new(FILES, &["a"])
                .change("  two\n", "  two\n  new\n  sub/deep/\n", true)
                .change("x\n", "", false)
                .ops(),
            ["delete x", "create a/new", "create a/sub/deep/"]
        );
        // a typed name isn't a copy of an entry with the same name
        assert_eq!(
            Edit::new(FILES, &["a"])
                .yank(1..2)
                .change("x\n", "x\none\n", true)
                .ops(),
            ["create one"]
        );
        // a new entry with others below it is a directory
        assert_eq!(
            Edit::new(FILES, &[])
                .change("z\n", "z\nc\n  d\n", true)
                .ops(),
            ["create c/", "create c/d"]
        );
        // what is in a deleted directory isn't deleted separately
        assert_eq!(
            Edit::new(FILES, &["a"])
                .change("a/\n  one\n  two\n", "", false)
                .ops(),
            ["delete a"]
        );
        // deleting in one step and adding in another isn't a rename
        assert_eq!(
            Edit::new(FILES, &[])
                .change("x\n", "", false)
                .change("y\n", "new\ny\n", true)
                .ops(),
            ["delete x", "create new"]
        );
    }

    #[test]
    fn cut_and_paste_moves() {
        let mut edit = Edit::new(FILES, &["a", "b"]);
        edit.yank(6..7).change("x\n", "", false);
        assert_eq!(edit.ops(), ["delete x"]);
        edit.change("b/\n", "b/\n  x\n", false);
        assert_eq!(edit.ops(), ["move x b/x"]);
        // the pasted line can still be renamed
        edit.change("  x", "  why", true);
        assert_eq!(edit.ops(), ["move x b/why"]);

        // the right one of two files with the same name
        let mut edit = Edit::new(FILES, &["a", "b"]);
        edit.yank(4..5)
            .change("b/\n  one\n", "b/\n", false)
            .change("x\n", "one\nx\n", false);
        assert_eq!(edit.ops(), ["move b/one one"]);

        // a directory with its entries
        let mut edit = Edit::new(FILES, &["a", "b"]);
        edit.yank(0..3)
            .change("a/\n  one\n  two\n", "", false)
            .change("b/\n", "b/\n  a/\n    one\n    two\n", false);
        assert_eq!(edit.ops(), ["move a b/a"]);

        // an entry that is kept from a deleted directory
        let mut edit = Edit::new(FILES, &["a"]);
        edit.yank(1..2)
            .change("  one\n", "", false)
            .change("x\n", "one\nx\n", false)
            .change("a/\n  two\n", "", false);
        assert_eq!(edit.ops(), ["delete a", "move a/one one"]);
    }

    #[test]
    fn yank_and_paste_copies() {
        let mut edit = Edit::new(FILES, &["a", "b"]);
        edit.yank(1..2).change("x\n", "x\none\n", false);
        assert_eq!(edit.ops(), ["copy a/one one"]);
        edit.change("x\none", "x\n1", true);
        assert_eq!(edit.ops(), ["copy a/one 1"]);

        let mut edit = Edit::new(FILES, &[]);
        edit.yank(2..3).change("x\n", "x\nx\n", false);
        assert_eq!(edit.error(), "x is listed twice");
        // the original can be renamed too
        edit.change("x\nx\n", "x1\nx2\n", true);
        assert_eq!(edit.ops(), ["move x x1", "copy x x2"]);

        // a closed directory, but not an open one
        let mut edit = Edit::new(FILES, &[]);
        edit.yank(0..1).change("b/\n", "c/\nb/\n", true);
        assert_eq!(edit.ops(), ["create c/"]);
        let mut edit = Edit::new(FILES, &[]);
        edit.yank(0..1)
            .change("b/\n", "a/\nb/\n", false)
            .change("a/\na/", "a/\nc/", true);
        assert_eq!(edit.ops(), ["copy a c"]);
        edit.change("c/\n", "d/\n", true);
        assert_eq!(edit.ops(), ["copy a d"]);
        // an open directory, with or without what is in it
        let mut edit = Edit::new(FILES, &["a"]);
        edit.yank(0..1).change("z\n", "z\na/\n", false);
        edit.change("z\na/", "z\nc/", true);
        assert_eq!(edit.ops(), ["copy a c"]);
        let mut edit = Edit::new(FILES, &["a"]);
        edit.yank(0..3)
            .change("z\n", "z\na/\n  one\n  two\n", false)
            .change("z\na/", "z\nc/", true);
        assert_eq!(edit.ops(), ["copy a c"]);
        edit.change("c/\n  one\n", "c/\n", false);
        assert_eq!(
            edit.error(),
            "What is in the copy of a can only be changed once it's on the disk"
        );
    }

    #[test]
    fn reordering_changes_nothing() {
        let mut edit = Edit::new(FILES, &["a"]);
        edit.change("x\ny\nz\n", "z\ny\nx\n", false);
        assert!(edit.ops().is_empty());
        edit.change("z\ny\n", "\n\ny\nz\n", false);
        assert!(edit.ops().is_empty());
    }

    #[test]
    fn toggle_keeps_changes() {
        let mut edit = Edit::new(FILES, &["a"]);
        edit.change("x", "ex", true);
        edit.toggle("b/").unwrap();
        assert_eq!(edit.text, "a/\n  one\n  two\nb/\n  one\nex\ny\nz\n");
        edit.toggle("a/").unwrap();
        assert_eq!(edit.text, "a/\nb/\n  one\nex\ny\nz\n");
        assert_eq!(edit.ops(), ["move x ex"]);

        // a renamed directory can be opened and closed
        edit.change("a/", "c/", true);
        edit.toggle("c/").unwrap();
        assert_eq!(edit.ops(), ["move a c", "move x ex"]);
        edit.toggle("c/").unwrap();
        assert_eq!(edit.ops(), ["move a c", "move x ex"]);

        // but not with changes in it
        edit.change("  one\n", "  1\n", true);
        assert!(edit.toggle("b/").is_err());
        assert_eq!(edit.ops(), ["move a c", "move b/one b/1", "move x ex"]);

        // closing a directory that an entry was pasted to would lose that
        let mut edit = Edit::new(FILES, &[]);
        edit.yank(2..3).change("x\n", "", false);
        edit.change("a/\n", "a/\n  x\n", false);
        edit.toggle("a/").unwrap();
        assert_eq!(edit.text, "a/\n  one\n  two\n  x\nb/\ny\nz\n");
        assert_eq!(edit.ops(), ["move x a/x"]);
        assert!(edit.toggle("a/").is_err());
    }

    #[test]
    fn undo_goes_back_to_what_was_known() {
        let mut edit = Edit::new(FILES, &["a"]);
        edit.change("x\n", "", false);
        let deleted = edit.revision;
        edit.toggle("a/").unwrap();
        assert_eq!(edit.ops(), ["delete x"]);
        // the directory is open again in the revision before
        assert_eq!(
            edit.listing.diff(deleted).unwrap(),
            [Op::Delete {
                path: edit.dir.path().join("x"),
                is_dir: false
            }]
        );
        assert!(edit.listing.diff(0).unwrap().is_empty());
    }

    #[test]
    fn invalid_lines() {
        for (old, new, error) in [
            ("x", "..", ".. isn't a valid name"),
            ("x", ".", ". isn't a valid name"),
            ("x", "/etc", "/etc isn't a valid name"),
            ("x", "q/../../e", "q/../../e isn't a valid name"),
            ("x", "q//e", "q//e isn't a valid name"),
            ("x", "y", "y is listed twice"),
            ("x", "x/", "x is a file, not a directory"),
            (
                "a/",
                "  a/",
                "a/ is indented, but there is no directory above it",
            ),
            (
                "x\ny",
                "x\n  y",
                "y is indented below x, which isn't a directory",
            ),
            ("x\n", "x\nb\n", "b is listed twice"),
            (
                "a/",
                "a/2",
                "a/2: the name of a directory ends at the slash",
            ),
        ] {
            let mut edit = Edit::new(FILES, &[]);
            assert_eq!(edit.change(old, new, true).error(), error);
        }
    }

    #[cfg(unix)]
    #[test]
    fn names_that_cannot_be_shown() {
        use std::os::unix::ffi::OsStrExt;
        let names: [&[u8]; 4] = [b"new\nline", b" space ", b"tab\there", b"\xff"];
        let mut edit = Edit::new(&["a/"], &[]);
        for name in names {
            let path = edit.dir.path().join(std::ffi::OsStr::from_bytes(name));
            std::fs::write(path, "").unwrap();
        }
        let root = edit.dir.path().to_path_buf();
        let config = FileExplorerConfig::default();
        let (listing, text) = Listing::read(root.clone(), &config, HashSet::new()).unwrap();
        edit.listing = listing;
        edit.listing.set_initial_revision(0);
        edit.text = text.as_str().into();
        assert_eq!(edit.text.len_lines(), 6);
        assert!(edit.ops().is_empty());

        // they can be moved, but their names can't be edited in part
        let line = edit.text.line(3).to_string();
        edit.change(&line, "", false)
            .change("a/\n", &format!("a/\n  {line}"), false);
        let [Op::Move { from, to, .. }] = &edit.listing.diff(edit.revision).unwrap()[..] else {
            panic!()
        };
        assert_eq!(from.file_name(), to.file_name());
        assert_eq!(to.parent(), Some(root.join("a").as_path()));
        edit.change("here", "there", true);
        if edit.listing.diff(edit.revision).is_ok() {
            panic!("a replaced character was written to the disk");
        }
    }
}
