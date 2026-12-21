mod handlers;
mod query;

use crate::{
    alt,
    compositor::{self, Component, Compositor, Context, Event, EventResult},
    ctrl, key, shift,
    ui::{
        self,
        document::{render_document, LinePos, TextRenderer},
        picker::query::PickerQuery,
        text_decorations::DecorationManager,
        EditorView,
    },
};
use futures_util::future::BoxFuture;
use helix_event::AsyncHook;
use nucleo::pattern::{CaseMatching, Normalization};
use nucleo::{Config, Nucleo};
use thiserror::Error;
use tokio::sync::mpsc::Sender;
use tui::{
    buffer::Buffer as Surface,
    layout::Constraint,
    text::{Span, Spans},
    widgets::{Block, BorderType, Cell, Row, Table},
};

use tui::widgets::Widget;

use std::{
    borrow::Cow,
    collections::HashMap,
    io::Read,
    num::NonZeroUsize,
    path::Path,
    sync::{
        atomic::{self, AtomicUsize},
        Arc,
    },
};

use crate::ui::{Prompt, PromptEvent};
use helix_core::{
    char_idx_at_visual_offset, fuzzy::MATCHER, movement::Direction,
    text_annotations::TextAnnotations, unicode::segmentation::UnicodeSegmentation, Position,
};
use helix_view::{
    editor::Action,
    graphics::{CursorKind, Margin, Modifier, Rect},
    input::KeyEvent,
    keyboard::{KeyCode, KeyModifiers},
    theme::Style,
    view::ViewPosition,
    Document, DocumentId, Editor,
};

use self::handlers::{DynamicQueryChange, DynamicQueryHandler, PreviewHighlightHandler};

pub const ID: &str = "picker";

pub const MIN_AREA_WIDTH_FOR_PREVIEW: u16 = 72;
pub const MIN_AREA_HEIGHT_FOR_STACKED_PREVIEW: u16 = 36;
/// Terminal cells are about 1:2 aspect ratio
const CELL_ASPECT: u16 = 2;
/// Biggest file size to preview in bytes
pub const MAX_FILE_SIZE_FOR_PREVIEW: u64 = 10 * 1024 * 1024;

#[derive(PartialEq, Eq, Hash)]
pub enum PathOrId<'a> {
    Id(DocumentId),
    Path(&'a Path),
}

impl<'a> From<&'a Path> for PathOrId<'a> {
    fn from(path: &'a Path) -> Self {
        Self::Path(path)
    }
}

impl From<DocumentId> for PathOrId<'_> {
    fn from(v: DocumentId) -> Self {
        Self::Id(v)
    }
}

type FileCallback<T> = Box<dyn for<'a> Fn(&'a Editor, &'a T) -> Option<FileLocation<'a>>>;

/// File path and range of lines (used to align and highlight lines)
pub type FileLocation<'a> = (PathOrId<'a>, Option<(usize, usize)>);

pub enum CachedPreview {
    Document(Box<Document>),
    Directory(Vec<(String, bool)>),
    Binary,
    LargeFile,
    NotFound,
}

// We don't store this enum in the cache so as to avoid lifetime constraints
// from borrowing a document already opened in the editor.
pub enum Preview<'picker, 'editor> {
    Cached(&'picker CachedPreview),
    EditorDocument(&'editor Document),
}

impl Preview<'_, '_> {
    fn document(&self) -> Option<&Document> {
        match self {
            Preview::EditorDocument(doc) => Some(doc),
            Preview::Cached(CachedPreview::Document(doc)) => Some(doc),
            _ => None,
        }
    }

    fn dir_content(&self) -> Option<&Vec<(String, bool)>> {
        match self {
            Preview::Cached(CachedPreview::Directory(dir_content)) => Some(dir_content),
            _ => None,
        }
    }

    /// Alternate text to show for the preview.
    fn placeholder(&self) -> &str {
        match *self {
            Self::EditorDocument(_) => "<Invalid file location>",
            Self::Cached(preview) => match preview {
                CachedPreview::Document(_) => "<Invalid file location>",
                CachedPreview::Directory(_) => "<Invalid directory location>",
                CachedPreview::Binary => "<Binary file>",
                CachedPreview::LargeFile => "<File too large to preview>",
                CachedPreview::NotFound => "<File not found>",
            },
        }
    }
}

fn inject_nucleo_item<T, D>(
    injector: &nucleo::Injector<T>,
    columns: &[Column<T, D>],
    item: T,
    editor_data: &D,
) {
    injector.push(item, |item, dst| {
        for (column, text) in columns.iter().filter(|column| column.filter).zip(dst) {
            *text = column.format_text(item, editor_data).into()
        }
    });
}

pub struct Injector<T, D> {
    dst: nucleo::Injector<T>,
    columns: Arc<[Column<T, D>]>,
    editor_data: Arc<D>,
    version: usize,
    picker_version: Arc<AtomicUsize>,
    /// A marker that requests a redraw when the injector drops.
    /// This marker causes the "running" indicator to disappear when a background job
    /// providing items is finished and drops. This could be wrapped in an [Arc] to ensure
    /// that the redraw is only requested when all Injectors drop for a Picker (which removes
    /// the "running" indicator) but the redraw handle is debounced so this is unnecessary.
    _redraw: helix_event::RequestRedrawOnDrop,
}

impl<I, D> Clone for Injector<I, D> {
    fn clone(&self) -> Self {
        Injector {
            dst: self.dst.clone(),
            columns: self.columns.clone(),
            editor_data: self.editor_data.clone(),
            version: self.version,
            picker_version: self.picker_version.clone(),
            _redraw: helix_event::RequestRedrawOnDrop,
        }
    }
}

#[derive(Error, Debug)]
#[error("picker has been shut down")]
pub struct InjectorShutdown;

impl<T, D> Injector<T, D> {
    pub fn push(&self, item: T) -> Result<(), InjectorShutdown> {
        if self.version != self.picker_version.load(atomic::Ordering::Relaxed) {
            return Err(InjectorShutdown);
        }

        inject_nucleo_item(&self.dst, &self.columns, item, &self.editor_data);
        Ok(())
    }
}

type ColumnFormatFn<T, D> = for<'a> fn(&'a T, &'a D) -> Cell<'a>;

pub struct Column<T, D> {
    name: Arc<str>,
    format: ColumnFormatFn<T, D>,
    /// Whether the column should be passed to nucleo for matching and filtering.
    /// `DynamicPicker` uses this so that the dynamic column (for example regex in
    /// global search) is not used for filtering twice.
    filter: bool,
    hidden: bool,
}

impl<T, D> Column<T, D> {
    pub fn new(name: impl Into<Arc<str>>, format: ColumnFormatFn<T, D>) -> Self {
        Self {
            name: name.into(),
            format,
            filter: true,
            hidden: false,
        }
    }

    /// A column which does not display any contents
    pub fn hidden(name: impl Into<Arc<str>>) -> Self {
        let format = |_: &T, _: &D| unreachable!();

        Self {
            name: name.into(),
            format,
            filter: false,
            hidden: true,
        }
    }

    pub fn without_filtering(mut self) -> Self {
        self.filter = false;
        self
    }

    fn format<'a>(&self, item: &'a T, data: &'a D) -> Cell<'a> {
        (self.format)(item, data)
    }

    fn format_text<'a>(&self, item: &'a T, data: &'a D) -> Cow<'a, str> {
        let text: String = self.format(item, data).content.into();
        text.into()
    }
}

/// Returns a new list of options to replace the contents of the picker
/// when called with the current picker query,
type DynQueryCallback<T, D> =
    fn(&str, &mut Editor, Arc<D>, &Injector<T, D>) -> BoxFuture<'static, anyhow::Result<()>>;

pub struct Picker<T: 'static + Send + Sync, D: 'static> {
    columns: Arc<[Column<T, D>]>,
    primary_column: usize,
    editor_data: Arc<D>,
    version: Arc<AtomicUsize>,
    matcher: Nucleo<T>,

    /// Current height of the completions box
    completion_height: u16,

    cursor: u32,
    prompt: Prompt,
    query: PickerQuery,

    /// Whether to show the preview panel (default true)
    show_preview: bool,
    /// Constraints for tabular formatting
    widths: Vec<Constraint>,

    callback_fn: PickerCallback<T>,
    default_action: Action,

    pub truncate_start: bool,
    /// Caches paths to documents
    preview_cache: HashMap<Arc<Path>, CachedPreview>,
    read_buffer: Vec<u8>,
    /// Given an item in the picker, return the file path and line number to display.
    file_fn: Option<FileCallback<T>>,
    /// An event handler for syntax highlighting the currently previewed file.
    preview_highlight_handler: Sender<Arc<Path>>,
    dynamic_query_handler: Option<Sender<DynamicQueryChange>>,
    /// Whether normal mode (Helix-style list motions) is active.
    /// `None` defers to `editor.config().picker.default_normal_mode`.
    normal_mode: Option<bool>,
    /// Pending numeric count prefix accumulated in normal mode (e.g. `5j`, `12k`).
    count: Option<NonZeroUsize>,
    /// Pending multi-key motion prefix in normal mode (e.g. `g` awaiting `g` or `e`).
    pending_key: Option<char>,
}

impl<T: 'static + Send + Sync, D: 'static + Send + Sync> Picker<T, D> {
    pub fn stream(
        columns: impl IntoIterator<Item = Column<T, D>>,
        editor_data: D,
    ) -> (Nucleo<T>, Injector<T, D>) {
        let columns: Arc<[_]> = columns.into_iter().collect();
        let matcher_columns = columns.iter().filter(|col| col.filter).count() as u32;
        assert!(matcher_columns > 0);
        let matcher = Nucleo::new(
            Config::DEFAULT,
            Arc::new(helix_event::redraw_requester()),
            None,
            matcher_columns,
        );
        let streamer = Injector {
            dst: matcher.injector(),
            columns,
            editor_data: Arc::new(editor_data),
            version: 0,
            picker_version: Arc::new(AtomicUsize::new(0)),
            _redraw: helix_event::RequestRedrawOnDrop,
        };
        (matcher, streamer)
    }

    pub fn new<C, O, F>(
        columns: C,
        primary_column: usize,
        options: O,
        editor_data: D,
        callback_fn: F,
    ) -> Self
    where
        C: IntoIterator<Item = Column<T, D>>,
        O: IntoIterator<Item = T>,
        F: Fn(&mut Context, &T, Action) + 'static,
    {
        let columns: Arc<[_]> = columns.into_iter().collect();
        let matcher_columns = columns
            .iter()
            .filter(|col: &&Column<T, D>| col.filter)
            .count() as u32;
        assert!(matcher_columns > 0);
        let matcher = Nucleo::new(
            Config::DEFAULT,
            Arc::new(helix_event::redraw_requester()),
            None,
            matcher_columns,
        );
        let injector = matcher.injector();
        for item in options {
            inject_nucleo_item(&injector, &columns, item, &editor_data);
        }
        Self::with(
            matcher,
            columns,
            primary_column,
            Arc::new(editor_data),
            Arc::new(AtomicUsize::new(0)),
            callback_fn,
        )
    }

    pub fn with_stream(
        matcher: Nucleo<T>,
        primary_column: usize,
        injector: Injector<T, D>,
        callback_fn: impl Fn(&mut Context, &T, Action) + 'static,
    ) -> Self {
        Self::with(
            matcher,
            injector.columns,
            primary_column,
            injector.editor_data,
            injector.picker_version,
            callback_fn,
        )
    }

    fn with(
        matcher: Nucleo<T>,
        columns: Arc<[Column<T, D>]>,
        default_column: usize,
        editor_data: Arc<D>,
        version: Arc<AtomicUsize>,
        callback_fn: impl Fn(&mut Context, &T, Action) + 'static,
    ) -> Self {
        assert!(!columns.is_empty());

        let prompt = Prompt::new(
            "".into(),
            None,
            ui::completers::none,
            |_editor: &mut Context, _pattern: &str, _event: PromptEvent| {},
        );

        let widths = columns
            .iter()
            .map(|column| Constraint::Length(column.name.chars().count() as u16))
            .collect();

        let query = PickerQuery::new(columns.iter().map(|col| &col.name).cloned(), default_column);

        Self {
            columns,
            primary_column: default_column,
            matcher,
            editor_data,
            version,
            cursor: 0,
            prompt,
            query,
            truncate_start: true,
            show_preview: true,
            callback_fn: Box::new(callback_fn),
            default_action: Action::Replace,
            completion_height: 0,
            widths,
            preview_cache: HashMap::new(),
            read_buffer: Vec::with_capacity(1024),
            file_fn: None,
            preview_highlight_handler: PreviewHighlightHandler::<T, D>::default().spawn(),
            dynamic_query_handler: None,
            normal_mode: None,
            count: None,
            pending_key: None,
        }
    }

    pub fn injector(&self) -> Injector<T, D> {
        Injector {
            dst: self.matcher.injector(),
            columns: self.columns.clone(),
            editor_data: self.editor_data.clone(),
            version: self.version.load(atomic::Ordering::Relaxed),
            picker_version: self.version.clone(),
            _redraw: helix_event::RequestRedrawOnDrop,
        }
    }

    pub fn truncate_start(mut self, truncate_start: bool) -> Self {
        self.truncate_start = truncate_start;
        self
    }

    pub fn with_normal_mode(mut self, normal_mode: bool) -> Self {
        self.normal_mode = Some(normal_mode);
        self
    }

    pub fn is_normal_mode(&self, editor: &Editor) -> bool {
        self.normal_mode
            .unwrap_or_else(|| editor.config().picker.default_normal_mode)
    }

    fn clear_pending(&mut self) {
        self.count = None;
        self.pending_key = None;
    }

    fn take_count(&mut self) -> u32 {
        self.pending_key = None;
        self.count
            .take()
            .map_or(1, |count| count.get().min(u32::MAX as usize) as u32)
    }

    fn normal_mode_indicator(&self, editor: &Editor) -> String {
        let label = &editor.config().statusline.mode.normal;
        match (self.count, self.pending_key) {
            (Some(count), Some(key)) => format!("[{label} {count}{key}]"),
            (Some(count), None) => format!("[{label} {count}]"),
            (None, Some(key)) => format!("[{label} {key}]"),
            (None, None) => format!("[{label}]"),
        }
    }

    pub fn with_preview(
        mut self,
        preview_fn: impl for<'a> Fn(&'a Editor, &'a T) -> Option<FileLocation<'a>> + 'static,
    ) -> Self {
        self.file_fn = Some(Box::new(preview_fn));
        // assumption: if we have a preview we are matching paths... If this is ever
        // not true this could be a separate builder function
        self.matcher.update_config(Config::DEFAULT.match_paths());
        self
    }

    pub fn with_history_register(mut self, history_register: Option<char>) -> Self {
        self.prompt.with_history_register(history_register);
        self
    }

    pub fn with_initial_cursor(mut self, cursor: u32) -> Self {
        self.cursor = cursor;
        self
    }

    pub fn with_dynamic_query(
        mut self,
        callback: DynQueryCallback<T, D>,
        debounce_ms: Option<u64>,
    ) -> Self {
        let handler = DynamicQueryHandler::new(callback, debounce_ms).spawn();
        let event = DynamicQueryChange {
            query: self.primary_query(),
            // Treat the initial query as a paste.
            is_paste: true,
        };
        helix_event::send_blocking(&handler, event);
        self.dynamic_query_handler = Some(handler);
        self
    }

    pub fn with_default_action(mut self, action: Action) -> Self {
        self.default_action = action;
        self
    }

    /// Move the cursor by a number of lines, either down (`Forward`) or up (`Backward`),
    /// wrapping around the ends of the list.
    pub fn move_by(&mut self, amount: u32, direction: Direction) {
        let len = self.matcher.snapshot().matched_item_count();

        if len == 0 {
            // No results, can't move.
            return;
        }

        let amount = (amount % len) as u64;
        let cursor = self.cursor.min(len - 1) as u64;
        let len = len as u64;

        match direction {
            Direction::Forward => {
                self.cursor = ((cursor + amount) % len) as u32;
            }
            Direction::Backward => {
                self.cursor = ((cursor + len - amount) % len) as u32;
            }
        }
    }

    /// Move the cursor by a number of lines, clamping at the first and last entry.
    pub fn move_by_clamped(&mut self, amount: u32, direction: Direction) {
        let len = self.matcher.snapshot().matched_item_count();

        if len == 0 {
            return;
        }

        match direction {
            Direction::Forward => {
                self.cursor = self.cursor.saturating_add(amount).min(len - 1);
            }
            Direction::Backward => {
                self.cursor = self.cursor.saturating_sub(amount);
            }
        }
    }

    /// Move the cursor down by exactly one page. After the last page comes the first page.
    pub fn page_up(&mut self) {
        self.move_by(self.completion_height as u32, Direction::Backward);
    }

    /// Move the cursor up by exactly one page. After the first page comes the last page.
    pub fn page_down(&mut self) {
        self.move_by(self.completion_height as u32, Direction::Forward);
    }

    /// Move the cursor to the first entry
    pub fn to_start(&mut self) {
        self.cursor = 0;
    }

    /// Move the cursor to the last entry
    pub fn to_end(&mut self) {
        self.cursor = self
            .matcher
            .snapshot()
            .matched_item_count()
            .saturating_sub(1);
    }

    /// Move the cursor to a 0-indexed entry, clamped to the valid range.
    pub fn to_index(&mut self, index: u32) {
        let len = self.matcher.snapshot().matched_item_count();
        if len == 0 {
            self.cursor = 0;
        } else {
            self.cursor = index.min(len - 1);
        }
    }

    pub fn selection(&self) -> Option<&T> {
        self.matcher
            .snapshot()
            .get_matched_item(self.cursor)
            .map(|item| item.data)
    }

    fn primary_query(&self) -> Arc<str> {
        self.query
            .get(&self.columns[self.primary_column].name)
            .cloned()
            .unwrap_or_else(|| "".into())
    }

    fn header_height(&self) -> u16 {
        if self.columns.len() > 1 {
            1
        } else {
            0
        }
    }

    pub fn toggle_preview(&mut self) {
        self.show_preview = !self.show_preview;
    }

    fn prompt_handle_event(&mut self, event: &Event, cx: &mut Context) -> EventResult {
        if let EventResult::Consumed(_) = self.prompt.handle_event(event, cx) {
            self.handle_prompt_change(matches!(event, Event::Paste(_)));
        }
        EventResult::Consumed(None)
    }

    fn handle_prompt_change(&mut self, is_paste: bool) {
        // TODO: better track how the pattern has changed
        let line = self.prompt.line();
        let old_query = self.query.parse(line);
        if self.query == old_query {
            return;
        }
        // If the query has meaningfully changed, reset the cursor to the top of the results.
        self.cursor = 0;
        // Have nucleo reparse each changed column.
        for (i, column) in self
            .columns
            .iter()
            .filter(|column| column.filter)
            .enumerate()
        {
            let pattern = self
                .query
                .get(&column.name)
                .map(|f| &**f)
                .unwrap_or_default();
            let old_pattern = old_query
                .get(&column.name)
                .map(|f| &**f)
                .unwrap_or_default();
            // Fastlane: most columns will remain unchanged after each edit.
            if pattern == old_pattern {
                continue;
            }
            let is_append = pattern.starts_with(old_pattern);
            self.matcher.pattern.reparse(
                i,
                pattern,
                CaseMatching::Smart,
                Normalization::Smart,
                is_append,
            );
        }
        // If this is a dynamic picker, notify the query hook that the primary
        // query might have been updated.
        if let Some(handler) = &self.dynamic_query_handler {
            let event = DynamicQueryChange {
                query: self.primary_query(),
                is_paste,
            };
            helix_event::send_blocking(handler, event);
        }
    }

    /// Get (cached) preview for the currently selected item. If a document corresponding
    /// to the path is already open in the editor, it is used instead.
    fn get_preview<'picker, 'editor>(
        &'picker mut self,
        editor: &'editor Editor,
    ) -> Option<(Preview<'picker, 'editor>, Option<(usize, usize)>)> {
        let current = self.selection()?;
        let (path_or_id, range) = (self.file_fn.as_ref()?)(editor, current)?;

        match path_or_id {
            PathOrId::Path(path) => {
                if let Some(doc) = editor.document_by_path(path) {
                    return Some((Preview::EditorDocument(doc), range));
                }

                if self.preview_cache.contains_key(path) {
                    // NOTE: we use `HashMap::get_key_value` here instead of indexing so we can
                    // retrieve the `Arc<Path>` key. The `path` in scope here is a `&Path` and
                    // we can cheaply clone the key for the preview highlight handler.
                    let (path, preview) = self.preview_cache.get_key_value(path).unwrap();
                    if matches!(preview, CachedPreview::Document(doc) if doc.syntax().is_none()) {
                        helix_event::send_blocking(&self.preview_highlight_handler, path.clone());
                    }
                    return Some((Preview::Cached(preview), range));
                }

                let path: Arc<Path> = path.into();
                let preview = std::fs::metadata(&path)
                    .and_then(|metadata| {
                        if metadata.is_dir() {
                            let files = super::directory_content(&path, editor)?;
                            let file_names: Vec<_> = files
                                .iter()
                                .filter_map(|(file_path, is_dir)| {
                                    let name = file_path
                                        .strip_prefix(&path)
                                        .map(|p| Some(p.as_os_str()))
                                        .unwrap_or_else(|_| file_path.file_name())?
                                        .to_string_lossy();
                                    if *is_dir {
                                        Some((format!("{}/", name), true))
                                    } else {
                                        Some((name.into_owned(), false))
                                    }
                                })
                                .collect();
                            Ok(CachedPreview::Directory(file_names))
                        } else if metadata.is_file() {
                            if metadata.len() > MAX_FILE_SIZE_FOR_PREVIEW {
                                return Ok(CachedPreview::LargeFile);
                            }
                            let is_binary = std::fs::File::open(&path).and_then(|file| {
                                // Read up to 1kb to detect the content type
                                let n = file.take(1024).read_to_end(&mut self.read_buffer)?;
                                let is_binary = crate::is_binary(&self.read_buffer[..n]);
                                self.read_buffer.clear();
                                Ok(is_binary)
                            })?;
                            if is_binary {
                                return Ok(CachedPreview::Binary);
                            }
                            let mut doc = Document::open(
                                &path,
                                None,
                                false,
                                editor.config.clone(),
                                editor.syn_loader.clone(),
                            )
                            .or(Err(std::io::Error::new(
                                std::io::ErrorKind::NotFound,
                                "Cannot open document",
                            )))?;
                            let loader = editor.syn_loader.load();
                            if let Some(language_config) = doc.detect_language_config(&loader) {
                                doc.language = Some(language_config);
                                // Asynchronously highlight the new document
                                helix_event::send_blocking(
                                    &self.preview_highlight_handler,
                                    path.clone(),
                                );
                            }
                            Ok(CachedPreview::Document(Box::new(doc)))
                        } else {
                            Err(std::io::Error::new(
                                std::io::ErrorKind::NotFound,
                                "Neither a dir, nor a file",
                            ))
                        }
                    })
                    .unwrap_or(CachedPreview::NotFound);
                self.preview_cache.insert(path.clone(), preview);
                Some((Preview::Cached(&self.preview_cache[&path]), range))
            }
            PathOrId::Id(id) => {
                let doc = editor.documents.get(&id).unwrap();
                Some((Preview::EditorDocument(doc), range))
            }
        }
    }

    fn render_picker(&mut self, area: Rect, surface: &mut Surface, cx: &mut Context) {
        let status = self.matcher.tick(10);
        let snapshot = self.matcher.snapshot();
        if status.changed {
            self.cursor = self
                .cursor
                .min(snapshot.matched_item_count().saturating_sub(1))
        }

        let text_style = cx.editor.theme.get("ui.text");
        let selected = cx.editor.theme.get("ui.text.focus");
        let highlight_style = cx.editor.theme.get("special").add_modifier(Modifier::BOLD);

        // -- Render the frame:
        // clear area
        let background = cx.editor.theme.get("ui.background");
        surface.clear_with(area, background);

        const BLOCK: Block<'_> = Block::bordered();

        // calculate the inner area inside the box
        let inner = BLOCK.inner(area);

        BLOCK.render(area, surface);

        // -- Render the input bar:

        let count = format!(
            "{}{}/{}",
            if status.running || self.matcher.active_injectors() > 0 {
                "(running) "
            } else {
                ""
            },
            snapshot.matched_item_count(),
            snapshot.item_count(),
        );

        let area = inner.clip_left(1).with_height(1);
        let right_width = count.len() as u16 + 1;
        let line_area = area.clip_right(right_width);

        if self.is_normal_mode(cx.editor) {
            let indicator = self.normal_mode_indicator(cx.editor);
            let badge_width = indicator.len() as u16 + 1;
            let prompt_area = line_area.clip_left(badge_width);
            if prompt_area.width > 0 {
                self.prompt.render(prompt_area, surface, cx);
            }
            let badge = Span::styled(indicator, cx.editor.theme.get("info"));
            surface.set_spans(area.x, area.y, &Spans::from(badge), line_area.width);
        } else {
            // render the prompt first since it will clear its background
            self.prompt.render(line_area, surface, cx);
        }

        surface.set_stringn(
            (area.x + area.width).saturating_sub(count.len() as u16 + 1),
            area.y,
            &count,
            (count.len()).min(area.width as usize),
            text_style,
        );

        // -- Separator
        let sep_style = cx.editor.theme.get("ui.background.separator");
        let borders = BorderType::line_symbols(BorderType::Plain);
        for x in inner.left()..inner.right() {
            if let Some(cell) = surface.get_mut(x, inner.y + 1) {
                cell.set_symbol(borders.horizontal).set_style(sep_style);
            }
        }

        // -- Render the contents:
        // subtract area of prompt from top
        let inner = inner.clip_top(2);
        let rows = inner.height.saturating_sub(self.header_height()) as u32;
        let offset = self.cursor - (self.cursor % std::cmp::max(1, rows));
        let cursor = self.cursor.saturating_sub(offset);
        let end = offset
            .saturating_add(rows)
            .min(snapshot.matched_item_count());
        let mut indices = Vec::new();
        let mut matcher = MATCHER.lock();
        matcher.config = Config::DEFAULT;
        if self.file_fn.is_some() {
            matcher.config.set_match_paths()
        }

        let options = snapshot.matched_items(offset..end).map(|item| {
            let mut widths = self.widths.iter_mut();
            let mut matcher_index = 0;

            Row::new(self.columns.iter().map(|column| {
                if column.hidden {
                    return Cell::default();
                }

                let Some(Constraint::Length(max_width)) = widths.next() else {
                    unreachable!();
                };
                let mut cell = column.format(item.data, &self.editor_data);
                let width = if column.filter {
                    snapshot.pattern().column_pattern(matcher_index).indices(
                        item.matcher_columns[matcher_index].slice(..),
                        &mut matcher,
                        &mut indices,
                    );
                    indices.sort_unstable();
                    indices.dedup();
                    let mut indices = indices.drain(..);
                    let mut next_highlight_idx = indices.next().unwrap_or(u32::MAX);
                    let mut span_list = Vec::new();
                    let mut current_span = String::new();
                    let mut current_style = Style::default();
                    let mut grapheme_idx = 0u32;
                    let mut width = 0;

                    let spans: &[Span] =
                        cell.content.lines.first().map_or(&[], |it| it.0.as_slice());
                    for span in spans {
                        // this looks like a bug on first glance, we are iterating
                        // graphemes but treating them as char indices. The reason that
                        // this is correct is that nucleo will only ever consider the first char
                        // of a grapheme (and discard the rest of the grapheme) so the indices
                        // returned by nucleo are essentially grapheme indecies
                        for grapheme in span.content.graphemes(true) {
                            let style = if grapheme_idx == next_highlight_idx {
                                next_highlight_idx = indices.next().unwrap_or(u32::MAX);
                                span.style.patch(highlight_style)
                            } else {
                                span.style
                            };
                            if style != current_style {
                                if !current_span.is_empty() {
                                    span_list.push(Span::styled(current_span, current_style))
                                }
                                current_span = String::new();
                                current_style = style;
                            }
                            current_span.push_str(grapheme);
                            grapheme_idx += 1;
                        }
                        width += span.width();
                    }

                    span_list.push(Span::styled(current_span, current_style));
                    cell = Cell::from(Spans::from(span_list));
                    matcher_index += 1;
                    width
                } else {
                    cell.content
                        .lines
                        .first()
                        .map(|line| line.width())
                        .unwrap_or_default()
                };

                if width as u16 > *max_width {
                    *max_width = width as u16;
                }

                cell
            }))
        });

        let mut table = Table::new(options)
            .style(text_style)
            .highlight_style(selected)
            .highlight_symbol(" > ")
            .column_spacing(1)
            .widths(&self.widths);

        // -- Header
        if self.columns.len() > 1 {
            let active_column = self.query.active_column(self.prompt.position());
            let header_style = cx.editor.theme.get("ui.picker.header");
            let header_column_style = cx.editor.theme.get("ui.picker.header.column");

            table = table.header(
                Row::new(self.columns.iter().map(|column| {
                    if column.hidden {
                        Cell::default()
                    } else {
                        let style =
                            if active_column.is_some_and(|name| Arc::ptr_eq(name, &column.name)) {
                                cx.editor.theme.get("ui.picker.header.column.active")
                            } else {
                                header_column_style
                            };

                        Cell::from(Span::styled(Cow::from(&*column.name), style))
                    }
                }))
                .style(header_style),
            );
        }

        use tui::widgets::TableState;

        table.render_table(
            inner,
            surface,
            &mut TableState {
                offset: 0,
                selected: Some(cursor as usize),
            },
            self.truncate_start,
        );
    }

    fn render_preview(&mut self, area: Rect, surface: &mut Surface, cx: &mut Context) {
        // -- Render the frame:
        // clear area
        let background = cx.editor.theme.get("ui.background");
        let text = cx.editor.theme.get("ui.text");
        let directory = cx.editor.theme.get("ui.text.directory");
        surface.clear_with(area, background);

        const BLOCK: Block<'_> = Block::bordered();

        // calculate the inner area inside the box
        let inner = BLOCK.inner(area);
        // 1 column gap on either side
        let margin = Margin::horizontal(1);
        let inner = inner.inner(margin);
        BLOCK.render(area, surface);

        if let Some((preview, range)) = self.get_preview(cx.editor) {
            let doc = match preview.document() {
                Some(doc)
                    if range.is_none_or(|(start, end)| {
                        start <= end && end <= doc.text().len_lines()
                    }) =>
                {
                    doc
                }
                _ => {
                    if let Some(dir_content) = preview.dir_content() {
                        for (i, (path, is_dir)) in
                            dir_content.iter().take(inner.height as usize).enumerate()
                        {
                            let style = if *is_dir { directory } else { text };
                            surface.set_stringn(
                                inner.x,
                                inner.y + i as u16,
                                path,
                                inner.width as usize,
                                style,
                            );
                        }
                        return;
                    }

                    let alt_text = preview.placeholder();
                    let x = inner.x + inner.width.saturating_sub(alt_text.len() as u16) / 2;
                    let y = inner.y + inner.height / 2;
                    surface.set_stringn(x, y, alt_text, inner.width as usize, text);
                    return;
                }
            };

            let mut offset = ViewPosition::default();
            if let Some((start_line, end_line)) = range {
                let height = end_line - start_line;
                let text = doc.text().slice(..);
                let start = text.line_to_char(start_line);
                let middle = text.line_to_char(start_line + height / 2);
                if height < inner.height as usize {
                    let text_fmt = doc.text_format(inner.width, None);
                    let annotations = TextAnnotations::default();
                    (offset.anchor, offset.vertical_offset) = char_idx_at_visual_offset(
                        text,
                        middle,
                        // align to middle
                        -(inner.height as isize / 2),
                        0,
                        &text_fmt,
                        &annotations,
                    );
                    if start < offset.anchor {
                        offset.anchor = start;
                        offset.vertical_offset = 0;
                    }
                } else {
                    offset.anchor = start;
                }
            }

            let loader = cx.editor.syn_loader.load();
            let config = cx.editor.config();

            let syntax_highlighter =
                EditorView::doc_syntax_highlighter(doc, offset.anchor, area.height, &loader);
            let mut overlay_highlights = Vec::new();
            if doc
                .language_config()
                .and_then(|config| config.rainbow_brackets)
                .unwrap_or(config.rainbow_brackets)
            {
                if let Some(overlay) = EditorView::doc_rainbow_highlights(
                    doc,
                    offset.anchor,
                    area.height,
                    &cx.editor.theme,
                    &loader,
                ) {
                    overlay_highlights.push(overlay);
                }
            }

            EditorView::doc_diagnostics_highlights_into(
                doc,
                &cx.editor.theme,
                &mut overlay_highlights,
            );

            let mut decorations = DecorationManager::default();

            if let Some((start, end)) = range {
                let style = cx
                    .editor
                    .theme
                    .try_get("ui.highlight")
                    .unwrap_or_else(|| cx.editor.theme.get("ui.selection"));
                let draw_highlight = move |renderer: &mut TextRenderer, pos: LinePos| {
                    if (start..=end).contains(&pos.doc_line) {
                        let area = Rect::new(
                            renderer.viewport.x,
                            pos.visual_line,
                            renderer.viewport.width,
                            1,
                        );
                        renderer.set_style(area, style)
                    }
                };
                decorations.add_decoration(draw_highlight);
            }

            render_document(
                surface,
                inner,
                doc,
                offset,
                // TODO: compute text annotations asynchronously here (like inlay hints)
                &TextAnnotations::default(),
                syntax_highlighter,
                overlay_highlights,
                &cx.editor.theme,
                decorations,
            );
        }
    }
}

impl<I: 'static + Send + Sync, D: 'static + Send + Sync> Picker<I, D> {
    fn layout(&self, area: Rect) -> (Rect, Option<Rect>) {
        // +---------+ +---------+    +---------+
        // |prompt   | |preview  |    |preview  |
        // +---------+ |         |    |         |
        // |picker   | |         |    |         |
        // |         | |         |    +---------+
        // +---------+ +---------+    |prompt   |
        //                            +---------+
        //                            |picker   |
        //                            +---------+
        if !self.show_preview || self.file_fn.is_none() {
            return (area, None);
        }
        let fits_beside = area.width > MIN_AREA_WIDTH_FOR_PREVIEW;
        let fits_stacked = area.height >= MIN_AREA_HEIGHT_FOR_STACKED_PREVIEW;
        let portrait = area.width < CELL_ASPECT * area.height;
        if fits_stacked && (portrait || !fits_beside) {
            let preview = area.with_height(area.height - area.height / 3);
            (area.clip_top(preview.height), Some(preview))
        } else if fits_beside {
            let picker = area.with_width(area.width / 2);
            (picker, Some(area.clip_left(picker.width)))
        } else {
            (area, None)
        }
    }
    fn handle_normal_mode_event(
        &mut self,
        mut key_event: KeyEvent,
        close_fn: impl FnOnce(&mut Self) -> EventResult,
    ) -> EventResult {
        // Strip SHIFT on character keys so shifted characters like `G` or `/`
        // (on keyboard layouts where `/` requires Shift) match uniformly.
        if matches!(key_event.code, KeyCode::Char(_)) {
            key_event.modifiers.remove(KeyModifiers::SHIFT);
        }

        if let Some(pending) = self.pending_key.take() {
            match (pending, key_event) {
                ('g', key!('g')) => {
                    if let Some(count) = self.count.take() {
                        self.to_index(count.get().saturating_sub(1).min(u32::MAX as usize) as u32);
                    } else {
                        self.to_start();
                    }
                }
                ('g', key!('e')) => {
                    self.count = None;
                    self.to_end();
                }
                _ => {
                    self.count = None;
                }
            }
            return EventResult::Consumed(None);
        }

        match key_event {
            key!(i @ '0'..='9') if self.count.is_some() => {
                let i = i.to_digit(10).unwrap() as usize;
                let count = self
                    .count
                    .unwrap()
                    .get()
                    .saturating_mul(10)
                    .saturating_add(i);
                if count <= 100_000_000 {
                    self.count = NonZeroUsize::new(count);
                }
            }
            key!(i @ '1'..='9') if self.count.is_none() => {
                let i = i.to_digit(10).unwrap() as usize;
                self.count = NonZeroUsize::new(i);
            }
            key!('j') => {
                let count = self.take_count();
                self.move_by_clamped(count, Direction::Forward);
            }
            key!('k') => {
                let count = self.take_count();
                self.move_by_clamped(count, Direction::Backward);
            }
            key!('g') => {
                self.pending_key = Some('g');
            }
            key!('G') => {
                if let Some(count) = self.count.take() {
                    self.to_index(count.get().saturating_sub(1).min(u32::MAX as usize) as u32);
                } else {
                    self.to_end();
                }
            }
            key!('/') | key!('i') | key!('a') => {
                self.normal_mode = Some(false);
                self.clear_pending();
            }
            key!('q') => {
                self.clear_pending();
                return close_fn(self);
            }
            key!(Esc) => {
                if self.count.is_some() {
                    self.clear_pending();
                } else {
                    return close_fn(self);
                }
            }
            _ => {
                self.clear_pending();
            }
        }

        EventResult::Consumed(None)
    }
}

impl<I: 'static + Send + Sync, D: 'static + Send + Sync> Component for Picker<I, D> {
    fn render(&mut self, area: Rect, surface: &mut Surface, cx: &mut Context) {
        let (picker_area, preview_area) = self.layout(area);
        self.render_picker(picker_area, surface, cx);
        if let Some(preview_area) = preview_area {
            self.render_preview(preview_area, surface, cx);
        }
    }

    fn handle_event(&mut self, event: &Event, ctx: &mut Context) -> EventResult {
        // TODO: keybinds for scrolling preview

        let key_event = match event {
            Event::Key(event) => *event,
            Event::Paste(..) => {
                if self.is_normal_mode(ctx.editor) {
                    self.normal_mode = Some(false);
                    self.clear_pending();
                }
                return self.prompt_handle_event(event, ctx);
            }
            Event::Resize(..) => return EventResult::Consumed(None),
            // Picker is a modal and should consume mouse events so clicks don't fall
            // through to the editor underneath
            Event::Mouse(_) => return EventResult::Consumed(None),
            _ => return EventResult::Ignored(None),
        };

        let close_fn = |picker: &mut Self| {
            // if the picker is very large don't store it as last_picker to avoid
            // excessive memory consumption
            let callback: compositor::Callback =
                if picker.matcher.snapshot().item_count() > 1_000_000 {
                    Box::new(|compositor: &mut Compositor, _ctx| {
                        // remove the layer
                        compositor.pop();
                    })
                } else {
                    // stop streaming in new items in the background, really we should
                    // be restarting the stream somehow once the picker gets
                    // reopened instead (like for an FS crawl) that would also remove the
                    // need for the special case above but that is pretty tricky
                    picker.version.fetch_add(1, atomic::Ordering::Relaxed);
                    Box::new(|compositor: &mut Compositor, _ctx| {
                        // remove the layer
                        compositor.last_picker = compositor.pop();
                    })
                };
            EventResult::Consumed(Some(callback))
        };

        // Keys that work regardless of picker mode
        match key_event {
            shift!(Tab) | key!(Up) | ctrl!('p') => {
                let count = self.take_count();
                self.move_by(count, Direction::Backward);
                return EventResult::Consumed(None);
            }
            key!(Tab) | key!(Down) | ctrl!('n') => {
                let count = self.take_count();
                self.move_by(count, Direction::Forward);
                return EventResult::Consumed(None);
            }
            key!(PageDown) | ctrl!('d') => {
                let count = self.take_count();
                self.move_by(
                    (self.completion_height as u32).saturating_mul(count),
                    Direction::Forward,
                );
                return EventResult::Consumed(None);
            }
            key!(PageUp) | ctrl!('u') => {
                let count = self.take_count();
                self.move_by(
                    (self.completion_height as u32).saturating_mul(count),
                    Direction::Backward,
                );
                return EventResult::Consumed(None);
            }
            key!(Home) => {
                self.clear_pending();
                self.to_start();
                return EventResult::Consumed(None);
            }
            key!(End) => {
                self.clear_pending();
                self.to_end();
                return EventResult::Consumed(None);
            }
            ctrl!('c') => {
                self.clear_pending();
                return close_fn(self);
            }
            alt!(Enter) => {
                self.clear_pending();
                if let Some(option) = self.selection() {
                    (self.callback_fn)(ctx, option, self.default_action);
                }
                return EventResult::Consumed(None);
            }
            key!(Enter) => {
                self.clear_pending();
                // If the prompt has a history completion and is empty, use enter to accept
                // that completion
                if let Some(completion) = self
                    .prompt
                    .first_history_completion(ctx.editor)
                    .filter(|_| self.prompt.line().is_empty())
                {
                    // The percent character is used by the query language and needs to be
                    // escaped with a backslash.
                    let completion = if completion.contains('%') {
                        completion.replace('%', "\\%")
                    } else {
                        completion.into_owned()
                    };
                    self.prompt.set_line(completion, ctx.editor);

                    // Inserting from the history register is a paste.
                    self.handle_prompt_change(true);
                    return EventResult::Consumed(None);
                } else {
                    if let Some(option) = self.selection() {
                        (self.callback_fn)(ctx, option, self.default_action);
                    }
                    if let Some(history_register) = self.prompt.history_register() {
                        if let Err(err) = ctx
                            .editor
                            .registers
                            .push(history_register, self.primary_query().to_string())
                        {
                            ctx.editor.set_error(err.to_string());
                        }
                    }
                    return close_fn(self);
                }
            }
            ctrl!('s') => {
                self.clear_pending();
                if let Some(option) = self.selection() {
                    (self.callback_fn)(ctx, option, Action::HorizontalSplit);
                }
                return close_fn(self);
            }
            ctrl!('v') => {
                self.clear_pending();
                if let Some(option) = self.selection() {
                    (self.callback_fn)(ctx, option, Action::VerticalSplit);
                }
                return close_fn(self);
            }
            ctrl!('t') => {
                self.clear_pending();
                self.toggle_preview();
                return EventResult::Consumed(None);
            }
            _ => {}
        }

        if self.is_normal_mode(ctx.editor) {
            return self.handle_normal_mode_event(key_event, close_fn);
        }

        match key_event {
            key!(Esc) => {
                self.normal_mode = Some(true);
                self.clear_pending();
                EventResult::Consumed(None)
            }
            _ => self.prompt_handle_event(event, ctx),
        }
    }

    fn cursor(&self, area: Rect, editor: &Editor) -> (Option<Position>, CursorKind) {
        if self.is_normal_mode(editor) {
            return (None, CursorKind::Hidden);
        }

        let (picker_area, _) = self.layout(area);
        let area = Block::bordered()
            .inner(picker_area)
            .clip_left(1)
            .with_height(1);

        self.prompt.cursor(area, editor)
    }

    fn required_size(&mut self, (width, height): (u16, u16)) -> Option<(u16, u16)> {
        let (picker_area, _) = self.layout(Rect::new(0, 0, width, height));
        self.completion_height = picker_area.height.saturating_sub(4 + self.header_height());
        Some((width, height))
    }

    fn id(&self) -> Option<&'static str> {
        Some(ID)
    }
}
impl<T: 'static + Send + Sync, D> Drop for Picker<T, D> {
    fn drop(&mut self) {
        // ensure we cancel any ongoing background threads streaming into the picker
        self.version.fetch_add(1, atomic::Ordering::Relaxed);
    }
}

type PickerCallback<T> = Box<dyn Fn(&mut Context, &T, Action)>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::Jobs;
    use arc_swap::{access::Map, ArcSwap};
    use helix_core::syntax;
    use helix_loader::workspace_trust::WorkspaceTrust;
    use helix_view::theme;

    struct Harness {
        editor: Editor,
        jobs: Jobs,
        picker: Picker<String, ()>,
    }

    impl Harness {
        fn new(default_normal_mode: bool, items: &[&str]) -> Self {
            let mut config = crate::config::Config::default();
            config.editor.picker.default_normal_mode = default_normal_mode;
            let config = Arc::new(ArcSwap::from_pointee(config));
            let handlers = helix_view::handlers::Handlers {
                completions: helix_view::handlers::completion::CompletionHandler::new(
                    tokio::sync::mpsc::channel(1).0,
                ),
                signature_hints: tokio::sync::mpsc::channel(1).0,
                auto_save: tokio::sync::mpsc::channel(1).0,
                document_colors: tokio::sync::mpsc::channel(1).0,
                document_links: tokio::sync::mpsc::channel(1).0,
                word_index: helix_view::handlers::word_index::Handler::spawn(),
                pull_diagnostics: tokio::sync::mpsc::channel(1).0,
                pull_all_documents_diagnostics: tokio::sync::mpsc::channel(1).0,
                code_action_hint: tokio::sync::mpsc::channel(1).0,
            };
            let editor = Editor::new(
                Rect::new(0, 0, 80, 24),
                Arc::new(theme::Loader::new(&[])),
                Arc::new(ArcSwap::from_pointee(syntax::Loader::default())),
                Arc::new(Map::new(config, |c: &crate::config::Config| &c.editor)),
                handlers,
                WorkspaceTrust::fully_trusted(),
            );
            let columns = [Column::new("item", |item: &String, _: &()| {
                Cell::from(item.as_str())
            })];
            let mut picker = Picker::new(
                columns,
                0,
                items.iter().map(|s| (*s).to_string()),
                (),
                |_, _, _| {},
            );
            picker.completion_height = 5;
            for _ in 0..100 {
                let status = picker.matcher.tick(10);
                if !status.running && picker.matcher.snapshot().item_count() == items.len() as u32 {
                    break;
                }
            }
            Self {
                editor,
                jobs: Jobs::new(),
                picker,
            }
        }

        fn event(&mut self, event: Event) -> bool {
            let mut ctx = Context {
                editor: &mut self.editor,
                scroll: None,
                jobs: &mut self.jobs,
            };
            matches!(
                self.picker.handle_event(&event, &mut ctx),
                EventResult::Consumed(Some(_))
            )
        }

        fn key(&mut self, key_event: KeyEvent) -> bool {
            self.event(Event::Key(key_event))
        }

        fn keys(&mut self, seq: &str) {
            for ch in seq.chars() {
                self.key(KeyEvent {
                    code: KeyCode::Char(ch),
                    modifiers: KeyModifiers::NONE,
                });
            }
        }
    }

    #[tokio::test]
    async fn normal_mode_motions() {
        let mut h = Harness::new(true, &["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]);

        h.keys("jk");
        assert_eq!(h.picker.cursor, 0);
        h.keys("k");
        assert_eq!(h.picker.cursor, 0);

        h.keys("12");
        assert_eq!(h.picker.normal_mode_indicator(&h.editor), "[NOR 12]");
        h.keys("j");
        assert_eq!(h.picker.cursor, 9);
        h.keys("4k");
        assert_eq!(h.picker.cursor, 5);

        h.keys("ge");
        assert_eq!(h.picker.cursor, 9);
        h.keys("gg");
        assert_eq!(h.picker.cursor, 0);
        h.key(shift!('G'));
        assert_eq!(h.picker.cursor, 9);
        h.keys("4g");
        assert_eq!(h.picker.normal_mode_indicator(&h.editor), "[NOR 4g]");
        h.keys("g");
        assert_eq!(h.picker.cursor, 3);
        h.keys("7");
        h.key(shift!('G'));
        assert_eq!(h.picker.cursor, 6);

        // Wrapping backward move_by handles counts larger than list length
        h.picker.move_by(23, Direction::Backward);
        assert_eq!(h.picker.cursor, 3);
        assert_eq!(h.editor.count, None);
    }

    #[tokio::test]
    async fn mode_transitions_and_closing() {
        let mut h = Harness::new(false, &["alpha", "beta", "gamma"]);
        assert!(!h.picker.is_normal_mode(&h.editor));

        // Esc switches Search -> Normal, then cancels pending state before closing
        assert!(!h.key(key!(Esc)));
        assert!(h.picker.is_normal_mode(&h.editor));
        h.keys("5");
        assert!(!h.key(key!(Esc)));
        assert_eq!(h.picker.count, None);
        h.keys("g");
        assert!(!h.key(key!(Esc)));
        assert_eq!(h.picker.pending_key, None);

        // '/', 'i', 'a' (and shifted '/') return to search mode
        for enter_key in [key!('/'), shift!('/'), key!('i'), key!('a')] {
            h.key(enter_key);
            assert!(!h.picker.is_normal_mode(&h.editor));
            h.key(key!(Esc));
            assert!(h.picker.is_normal_mode(&h.editor));
        }

        // Paste exits normal mode into search mode
        h.event(Event::Paste("beta".into()));
        assert!(!h.picker.is_normal_mode(&h.editor));
        assert_eq!(h.picker.prompt.line(), "beta");

        // Esc closes from normal mode; q also closes from normal mode
        assert!(!h.key(key!(Esc)));
        assert!(h.key(key!('q')));
        assert!(h.key(key!(Esc)));
    }

    #[tokio::test]
    async fn search_mode_isolation_and_render() {
        let mut h = Harness::new(false, &["alpha", "beta", "gamma"]);
        h.keys("alp");

        // Shared navigation keys must not mutate prompt text in search mode
        for k in [ctrl!('u'), ctrl!('d'), ctrl!('n'), ctrl!('p'), key!(Tab)] {
            h.key(k);
        }
        assert_eq!(h.picker.prompt.line(), "alp");

        let area = Rect::new(0, 0, 50, 10);
        assert!(h.picker.cursor(area, &h.editor).0.is_some());

        // Normal mode hides cursor and renders [NOR] without overlapping the query
        h.key(key!(Esc));
        assert_eq!(h.picker.cursor(area, &h.editor), (None, CursorKind::Hidden));

        let mut surface = Surface::empty(area);
        let mut ctx = Context {
            editor: &mut h.editor,
            scroll: None,
            jobs: &mut h.jobs,
        };
        h.picker.render(area, &mut surface, &mut ctx);
        let row: String = (0..area.width)
            .map(|x| surface.get(x, 1).unwrap().symbol.as_str())
            .collect();
        assert!(row.contains("[NOR] alp"), "got: {row:?}");
        assert!(h.key(ctrl!('c')));
    }
}
