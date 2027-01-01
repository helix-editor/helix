//! A terminal docked beside the splits.
//!
//! [`process`] runs the program in a terminal emulator. What is on the screen depends on the mode:
//!
//! - In insert mode, keys go to the program and its screen is drawn as it is. [`keys`] has the
//!   encoding.
//! - Otherwise the pane shows a document with the scrollback and the screen, so that everything
//!   that doesn't edit text works like in any other buffer. [`content`] reads it from the emulator.
//!   It follows the output for as long as the cursor is on the last line.

mod content;
mod keys;
mod process;

use std::{
    path::Path,
    time::{Duration, Instant},
};

use alacritty_terminal::{
    event::Event as TermEvent,
    grid::Scroll,
    term::{ClipboardType, TermMode},
    vte::ansi::{CursorShape, NamedColor, Rgb},
};
use helix_core::{Position, Selection};
use helix_view::{
    doc_mut,
    document::Mode,
    graphics::{Color, CursorKind, Rect},
    input::{KeyEvent, MouseButton, MouseEvent, MouseEventKind},
    keyboard::KeyModifiers,
    tree::DockKind,
    view_mut, DocumentId, Editor, View, ViewId,
};
use tui::buffer::Buffer as Surface;

use crate::{compositor::Compositor, ctrl, key, ui::EditorView};

use content::Content;
use process::{Process, Size};

/// Reading the output for the document may take this part of the time.
const MAX_SYNC_LOAD: u32 = 8;

/// The size of the terminal until the pane has one.
const INITIAL_SIZE: (u16, u16) = (80, 24);

/// Opens the terminal and types into it, or hides it. The program goes on while it's hidden.
pub fn toggle(compositor: &mut Compositor, editor: &mut Editor) {
    if editor.tree.docked(DockKind::Terminal).is_some() {
        hide(editor);
    } else {
        focus(compositor, editor);
    }
}

/// Moves the focus to the terminal to type into it, and opens it first if it's closed.
pub fn focus(compositor: &mut Compositor, editor: &mut Editor) {
    let Some(editor_view) = compositor.find::<EditorView>() else {
        return;
    };
    let view_id = match editor_view.terminal.open(editor) {
        Ok(view_id) => view_id,
        Err(err) => {
            editor.set_error(format!("Unable to start the terminal: {err}"));
            return;
        }
    };
    if editor.tree.is_visible(view_id) {
        editor_view.focus_view(editor, view_id);
        editor_view.terminal.start_typing(editor);
    } else {
        hide(editor);
        editor.set_error("Not enough room for the terminal");
    }
}

/// Closes the pane. The program goes on.
pub fn hide(editor: &mut Editor) {
    if let Some(view_id) = editor.tree.docked(DockKind::Terminal) {
        editor.close(view_id);
    }
}

/// Ends the program and closes the pane.
pub fn kill(compositor: &mut Compositor, editor: &mut Editor) {
    if let Some(editor_view) = compositor.find::<EditorView>() {
        editor_view.terminal.pane = None;
    }
    hide(editor);
}

struct Pane {
    process: Process,
    /// The name of the program, which is shown until it sets a title.
    name: String,
    title: Option<String>,
    /// Not there while the pane is hidden.
    view: Option<(ViewId, DocumentId)>,
    /// What is in the document.
    content: Content,
    /// Whether the document has to be updated even without new output.
    is_stale: bool,
    was_typing: bool,
    /// Whether the program was told that it has the focus.
    has_focus: bool,
    last_sync: Option<Sync>,
    /// Where the mouse button was pressed while typing.
    pressed: Option<(u16, u16)>,
}

struct Sync {
    end: Instant,
    duration: Duration,
    /// Whether another one is already planned.
    is_scheduled: bool,
}

pub struct Terminal {
    pane: Option<Pane>,
    /// Whether the terminal that Helix runs in has the focus.
    pub is_host_focused: bool,
}

impl Default for Terminal {
    fn default() -> Self {
        Self {
            pane: None,
            is_host_focused: true,
        }
    }
}

impl Pane {
    fn spawn(editor: &Editor) -> std::io::Result<Self> {
        let config = &editor.config().terminal_pane;
        let size = Size::new(INITIAL_SIZE.0, INITIAL_SIZE.1);
        let directory = helix_stdx::env::current_working_dir();
        let process = Process::spawn(&config.shell, directory, size, config.scrollback)?;
        let program = config.shell.first().cloned();
        let program = program.or_else(|| std::env::var("SHELL").ok());
        let name = program
            .as_ref()
            .and_then(|program| Path::new(program).file_name())
            .map_or_else(|| "terminal".into(), |name| name.to_string_lossy().into());
        Ok(Self {
            process,
            name,
            title: None,
            view: None,
            content: Content::default(),
            is_stale: true,
            was_typing: false,
            has_focus: false,
            last_sync: None,
            pressed: None,
        })
    }

    fn show(&mut self, editor: &mut Editor) -> ViewId {
        if let Some((view_id, _)) = self.view {
            return view_id;
        }
        let (view_id, doc_id) = editor.open_terminal_pane(self.name.clone());
        self.view = Some((view_id, doc_id));
        self.content = Content {
            text: editor.documents[&doc_id].text().to_string(),
            ..Default::default()
        };
        // go to the end of the output
        self.was_typing = true;
        view_id
    }

    fn is_focused(&self, editor: &Editor) -> bool {
        self.view
            .is_some_and(|(view_id, _)| editor.tree.focus == view_id)
    }

    fn is_typing(&self, editor: &Editor) -> bool {
        editor.mode == Mode::Insert && self.is_focused(editor)
    }

    /// Does what the program asked for. Returns `false` if it ended.
    fn handle_events(&mut self, editor: &mut Editor) -> bool {
        while let Some(event) = self.process.next_event() {
            match event {
                TermEvent::Title(title) => {
                    let title = title.replace(char::is_control, "");
                    self.title = Some(title).filter(|title| !title.trim().is_empty());
                }
                TermEvent::ResetTitle => self.title = None,
                TermEvent::ClipboardStore(clipboard, text) => {
                    let register = match clipboard {
                        ClipboardType::Clipboard => '+',
                        ClipboardType::Selection => '*',
                    };
                    if let Err(err) = editor.registers.write(register, vec![text]) {
                        editor.set_error(err.to_string());
                    }
                }
                TermEvent::ColorRequest(index, format) => {
                    // programs use this to find out whether the background is dark
                    let color = if index == NamedColor::Background as usize {
                        editor.theme.get("ui.background").bg
                    } else if index == NamedColor::Foreground as usize {
                        editor.theme.get("ui.text").fg
                    } else {
                        None
                    };
                    if let Some(Color::Rgb(r, g, b)) = color {
                        self.process.send(format(Rgb { r, g, b }).into_bytes());
                    }
                }
                TermEvent::ChildExit(status) if !status.success() => {
                    editor.set_error(format!("{} ended with {status}", self.name));
                }
                TermEvent::Exit => return false,
                _ => (),
            }
        }
        true
    }

    /// Brings the document up to date. `is_leaving` is set if the screen of the program was shown
    /// until now.
    fn sync_document(
        &mut self,
        editor: &mut Editor,
        (view_id, doc_id): (ViewId, DocumentId),
        is_leaving: bool,
    ) {
        let (content, is_scrolled) = self.process.with_term(|term| {
            let is_scrolled = term.grid().display_offset() > 0;
            (Content::read(term), is_scrolled)
        });
        let changes = content::diff(&self.content.text, &content.text);

        let is_selecting = editor.mode == Mode::Select && editor.tree.focus == view_id;
        let is_focused = editor.tree.focus == view_id;
        let view = view_mut!(editor, view_id);
        let doc = doc_mut!(editor, &doc_id);
        let old_line = doc.text().char_to_line(self.content.cursor);
        let selection = doc.selection(view_id);
        let is_following = is_leaving
            || !is_selecting
                && selection.len() == 1
                && selection.primary().len() <= 1
                && selection.primary().cursor_line(doc.text().slice(..)) >= old_line;

        doc.update_terminal(view, changes, content.styles.clone());

        if is_following {
            let text = doc.text();
            let target = if is_leaving && is_scrolled {
                content.top
            } else {
                content.cursor
            };
            let line = doc.selection(view_id).primary().cursor_line(text.slice(..));
            // the cursor can be moved within the last line
            if is_leaving || !is_focused || line != text.char_to_line(target) {
                doc.set_selection(view_id, Selection::point(target));
            }
            let mut offset = doc.view_offset(view_id);
            offset.anchor = content.top;
            offset.vertical_offset = 0;
            offset.horizontal_offset = 0;
            doc.set_view_offset(view_id, offset);
        }
        view.ensure_cursor_in_view(doc, 0);
        self.content = content;
    }

    /// Follows what was done in the editor and by the program. Returns `false` if it ended.
    fn sync(&mut self, editor: &mut Editor, is_host_focused: bool) -> bool {
        if !self.handle_events(editor) {
            return false;
        }
        if editor.tree.docked(DockKind::Terminal) != self.view.map(|(view_id, _)| view_id) {
            self.view = None;
        }

        let is_typing = self.is_typing(editor);
        let has_focus = is_typing && is_host_focused;
        if self.has_focus != has_focus {
            self.has_focus = has_focus;
            if self.process.mode().contains(TermMode::FOCUS_IN_OUT) {
                let report = if has_focus { b"\x1b[I" } else { b"\x1b[O" };
                self.process.send(report.to_vec());
            }
        }

        let Some((view_id, doc_id)) = self.view else {
            return true;
        };
        let doc = doc_mut!(editor, &doc_id);
        if let Some(pane) = &mut doc.pane {
            let name = self.title.as_ref().unwrap_or(&self.name);
            if pane.name != *name {
                pane.name.clone_from(name);
            }
        }
        if doc.take_rejected_edit() {
            editor.set_error("The output of the terminal can't be edited, i types into it");
        }
        if editor.tree.is_visible(view_id) {
            let area = editor
                .tree
                .get(view_id)
                .inner_area(&editor.documents[&doc_id]);
            self.is_stale |= self.process.resize(Size::new(area.width, area.height));
        }

        self.is_stale |= self.process.take_dirty();
        if is_typing {
            self.was_typing = true;
            return true;
        }
        let is_leaving = std::mem::take(&mut self.was_typing);
        self.pressed = self.pressed.filter(|_| !is_leaving);
        if !is_leaving && (!self.is_stale || self.is_postponed()) {
            return true;
        }
        self.is_stale = false;
        let start = Instant::now();
        self.sync_document(editor, (view_id, doc_id), is_leaving);
        self.last_sync = Some(Sync {
            end: Instant::now(),
            duration: start.elapsed(),
            is_scheduled: false,
        });
        true
    }

    /// Reading a long scrollback takes some time. So that the editor stays responsive when there is
    /// a lot of output, this makes sure that it isn't done too often.
    fn is_postponed(&mut self) -> bool {
        let Some(last) = &mut self.last_sync else {
            return false;
        };
        let wait = (last.duration * MAX_SYNC_LOAD).saturating_sub(last.end.elapsed());
        if wait.is_zero() {
            return false;
        }
        if !last.is_scheduled {
            last.is_scheduled = true;
            tokio::spawn(async move {
                tokio::time::sleep(wait).await;
                helix_event::request_redraw();
            });
        }
        true
    }

    fn stop_typing(&mut self, editor: &mut Editor, is_host_focused: bool) -> bool {
        editor.enter_normal_mode();
        self.sync(editor, is_host_focused)
    }

    fn paste(&self, text: &str) {
        let bytes = keys::encode_paste(text, self.process.mode());
        self.process.input(bytes);
    }

    fn paste_register(&self, editor: &mut Editor, register: char, count: usize) {
        let Some(values) = editor.registers.read(register, editor) else {
            return;
        };
        let values: Vec<_> = values
            .map(|value| value.trim_end_matches(['\r', '\n']).to_string())
            .collect();
        // a yanked line must not run as a command before it was confirmed with Enter
        let text = values.join("\n");
        if !text.is_empty() {
            self.paste(&text.repeat(count));
        }
    }

    /// The area of the output if the position is in it.
    fn area_at(&self, editor: &Editor, column: u16, row: u16) -> Option<Rect> {
        let (view_id, doc_id) = self.view?;
        let area = editor
            .tree
            .get(view_id)
            .inner_area(&editor.documents[&doc_id]);
        let is_inside = (area.left()..area.right()).contains(&column)
            && (area.top()..area.bottom()).contains(&row);
        is_inside.then_some(area)
    }
}

impl Terminal {
    /// Shows the terminal, and starts it if nothing runs in it.
    fn open(&mut self, editor: &mut Editor) -> std::io::Result<ViewId> {
        self.sync(editor);
        if self.pane.is_none() {
            self.pane = Some(Pane::spawn(editor)?);
        }
        let pane = self.pane.as_mut().unwrap();
        Ok(pane.show(editor))
    }

    /// Follows what was done in the editor and by the program since the last call.
    pub fn sync(&mut self, editor: &mut Editor) {
        let Some(pane) = &mut self.pane else {
            return;
        };
        if !pane.sync(editor, self.is_host_focused) {
            self.pane = None;
            hide(editor);
        }
    }

    fn focused(&mut self, editor: &Editor) -> Option<&mut Pane> {
        self.pane.as_mut().filter(|pane| pane.is_focused(editor))
    }

    /// Whether keys go to the program.
    pub fn is_typing(&self, editor: &Editor) -> bool {
        let pane = self.pane.as_ref();
        pane.is_some_and(|pane| pane.is_typing(editor))
    }

    fn start_typing(&mut self, editor: &mut Editor) {
        if let Some(pane) = self.focused(editor) {
            pane.process.scroll(Scroll::Bottom);
            editor.mode = Mode::Insert;
        }
    }

    /// Leaves insert mode and shows the output as a document.
    fn stop_typing(&mut self, editor: &mut Editor) {
        let Some(pane) = &mut self.pane else {
            return;
        };
        if !pane.stop_typing(editor, self.is_host_focused) {
            self.sync(editor);
        }
    }

    /// Sends a key to the program in insert mode.
    pub fn handle_key(&mut self, editor: &mut Editor, key: KeyEvent) -> bool {
        if !self.is_typing(editor) {
            return false;
        }
        let Some(pane) = &self.pane else {
            return false;
        };
        let mode = pane.process.mode();
        let is_exit = match key {
            // Some terminals send the same for both.
            ctrl!('\\') | ctrl!('4') => true,
            key!(Esc) => {
                editor.config().terminal_pane.escape_to_normal_mode
                    && !mode.contains(TermMode::ALT_SCREEN)
            }
            _ => false,
        };
        if is_exit {
            self.stop_typing(editor);
        } else {
            pane.process.input(keys::encode_key(key, mode));
        }
        true
    }

    /// Sends text that was pasted into the outer terminal to the program.
    pub fn handle_paste(&mut self, editor: &Editor, text: &str) -> bool {
        match self.focused(editor) {
            Some(pane) => pane.paste(text),
            None => return false,
        }
        true
    }

    /// Called before a command is executed. Returns whether it was handled.
    pub fn handle_command(
        &mut self,
        editor: &mut Editor,
        command: &str,
        register: Option<char>,
        count: usize,
    ) -> bool {
        let Some(pane) = self.focused(editor) else {
            return false;
        };
        let register = match command {
            "insert_mode"
            | "append_mode"
            | "insert_at_line_start"
            | "insert_at_line_end"
            | "open_below"
            | "open_above" => {
                self.start_typing(editor);
                return true;
            }
            "paste_after" | "paste_before" | "replace_with_yanked" => {
                register.unwrap_or(editor.config().default_yank_register)
            }
            "paste_clipboard_after"
            | "paste_clipboard_before"
            | "replace_selections_with_clipboard" => '+',
            "paste_primary_clipboard_after"
            | "paste_primary_clipboard_before"
            | "replace_selections_with_primary_clipboard" => '*',
            // these would go on to insert mode
            "change_selection" | "change_selection_noyank" => {
                editor.set_error("The output of the terminal can't be edited, i types into it");
                return true;
            }
            "hsplit" | "vsplit" => {
                editor.set_error("The terminal can't be split");
                return true;
            }
            _ => return false,
        };
        pane.paste_register(editor, register, count);
        if editor.mode == Mode::Select {
            editor.mode = Mode::Normal;
        }
        true
    }

    /// Returns whether the event was handled.
    pub fn handle_mouse(&mut self, editor: &mut Editor, event: &MouseEvent) -> bool {
        let Some(pane) = &mut self.pane else {
            return false;
        };
        let MouseEvent {
            kind,
            column,
            row,
            modifiers,
        } = *event;
        let area = pane.area_at(editor, column, row);
        if area.is_some()
            && kind == MouseEventKind::Up(MouseButton::Middle)
            && !(pane.is_typing(editor) && keys::wants_mouse(kind, pane.process.mode()))
        {
            let config = editor.config();
            if config.middle_click_paste {
                pane.paste_register(editor, config.mouse_yank_register, 1);
            }
            return true;
        }
        if !pane.is_typing(editor) {
            return false;
        }

        let mode = pane.process.mode();
        // Shift always selects text
        if !modifiers.contains(KeyModifiers::SHIFT) && keys::wants_mouse(kind, mode) {
            let Some(area) = area else {
                return false;
            };
            let bytes = keys::encode_mouse(event, column - area.x, row - area.y, mode);
            pane.process.send(bytes);
            return true;
        }
        match kind {
            MouseEventKind::Down(MouseButton::Left) if area.is_some() => {
                pane.pressed = Some((column, row));
                true
            }
            MouseEventKind::Up(MouseButton::Left) => pane.pressed.take().is_some(),
            MouseEventKind::Drag(MouseButton::Left) => {
                let Some((column, row)) = pane.pressed.take() else {
                    return false;
                };
                // select text in the document, from where the button was pressed
                self.stop_typing(editor);
                let Some((view_id, doc_id)) = self.pane.as_ref().and_then(|pane| pane.view) else {
                    return true;
                };
                let view = editor.tree.get(view_id);
                let doc = doc_mut!(editor, &doc_id);
                if let Some(pos) = view.pos_at_screen_coords(doc, row, column, true) {
                    doc.set_selection(view_id, Selection::point(pos));
                }
                false
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if area.is_some() => {
                let is_up = kind == MouseEventKind::ScrollUp;
                let lines = editor.config().scroll_lines.unsigned_abs();
                if mode.contains(TermMode::ALT_SCREEN) {
                    // there is no scrollback, but most programs scroll with the arrow keys
                    if mode.contains(TermMode::ALTERNATE_SCROLL) {
                        let key = if is_up { key!(Up) } else { key!(Down) };
                        pane.process.send(keys::encode_key(key, mode).repeat(lines));
                    }
                } else {
                    let lines = lines.min(i32::MAX as usize) as i32;
                    let delta = if is_up { lines } else { -lines };
                    pane.process.scroll(Scroll::Delta(delta));
                }
                true
            }
            _ => false,
        }
    }

    /// Draws the screen of the program if keys go to it. Otherwise the document has to be drawn.
    pub fn render(&self, editor: &Editor, view: &View, surface: &mut Surface) -> bool {
        let Some(pane) = &self.pane else {
            return false;
        };
        if !pane.is_typing(editor) || editor.tree.focus != view.id {
            return false;
        }
        let area = view.inner_area(&editor.documents[&view.doc]);
        let style = editor.theme.get("ui.text");
        pane.process
            .with_term(|term| content::render(term, area, surface, style));
        true
    }

    /// The cursor of the program if keys go to it.
    pub fn cursor(&self, editor: &Editor) -> Option<(Option<Position>, CursorKind)> {
        let pane = self.pane.as_ref().filter(|pane| pane.is_typing(editor))?;
        let (view_id, doc_id) = pane.view?;
        let area = editor
            .tree
            .get(view_id)
            .inner_area(&editor.documents[&doc_id]);
        let (cursor, shape) = pane
            .process
            .with_term(|term| (content::cursor(term), term.cursor_style().shape));
        let Some((column, row)) = cursor.filter(|&(column, row)| {
            // the terminal is resized with the next frame
            column < area.width && row < area.height
        }) else {
            return Some((None, CursorKind::Hidden));
        };
        let kind = match shape {
            CursorShape::Block | CursorShape::HollowBlock => CursorKind::Block,
            CursorShape::Underline => CursorKind::Underline,
            CursorShape::Beam => CursorKind::Bar,
            CursorShape::Hidden => CursorKind::Hidden,
        };
        let position = Position::new((area.y + row).into(), (area.x + column).into());
        Some((Some(position), kind))
    }
}
