//! A conversation with a coding agent in a pane beside the splits, over the Agent Client Protocol.
//!
//! The pane has two documents. One has the conversation: [`transcript`] renders it as Markdown, and
//! it can't be edited. The other one is below it and has the message that the user writes, which is
//! edited like any other buffer. [`client`] runs the agent, and [`protocol`] has what it sends.
//!
//! What the agent sends is handled in [`Agent::sync`], which is called before each frame.

mod client;
pub(crate) mod completion;
mod message;
mod permission;
mod protocol;
mod transcript;

use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    time::SystemTime,
};

use helix_core::{line_ending::line_end_char_index, Rope, Selection, Transaction};
use helix_loader::workspace_trust::TrustQuery;
use helix_view::{
    align_view, doc, doc_mut, document::Mode, editor::Action, input::KeyEvent, tree::DockKind,
    view_mut, Align, DocumentId, Editor, ViewId,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    commands::{self, typed::reload_document},
    compositor::Compositor,
    ctrl, job, key, shift,
    ui::{overlay::overlaid, EditorView, Picker, PickerColumn},
};

use client::{Client, Message};
use completion::Files;
use permission::Permission;
use protocol::{
    Command, ConfigChoice, ConfigOption, NewSession, PermissionRequest, SessionUpdate, Update,
};
use transcript::Transcript;

/// The command that starts a new conversation.
const CLEAR_COMMAND: &str = "clear";

const INSTALL_HINT: &str = "npm install -g @agentclientprotocol/claude-agent-acp";
const TRUST_HINT: &str =
    "The agent runs what this workspace sets up for it, use :workspace-trust to allow that";
const LOGIN_HINT: &str = "Run `claude` in a terminal to log in, then start a new session.";

/// Opens the pane to write a message, or hides it. The agent goes on while it's hidden.
pub fn toggle(compositor: &mut Compositor, editor: &mut Editor) {
    if editor.tree.docked(DockKind::Agent).is_some() {
        hide(editor);
    } else {
        focus(compositor, editor);
    }
}

/// Moves the focus to the message, and opens the pane and starts the agent if needed. Returns
/// whether this was possible.
pub fn focus(compositor: &mut Compositor, editor: &mut Editor) -> bool {
    let Some(editor_view) = compositor.find::<EditorView>() else {
        return false;
    };
    let Some(panes) = editor_view.agent.open(editor) else {
        return false;
    };
    editor_view.focus_view(editor, panes.prompt.0);
    editor.mode = Mode::Insert;
    true
}

/// Closes the pane. The agent goes on.
pub fn hide(editor: &mut Editor) {
    for kind in [DockKind::AgentPrompt, DockKind::Agent] {
        if let Some(view_id) = editor.tree.docked(kind) {
            editor.close(view_id);
        }
    }
}

/// Ends the agent and closes the pane.
pub fn end(compositor: &mut Compositor, editor: &mut Editor) {
    if let Some(editor_view) = compositor.find::<EditorView>() {
        editor_view.agent = Agent::default();
    }
    hide(editor);
}

/// Starts over with an empty conversation.
pub fn new_session(compositor: &mut Compositor, editor: &mut Editor) {
    let Some(editor_view) = compositor.find::<EditorView>() else {
        return;
    };
    if editor_view.agent.is_running() {
        editor.set_error("The agent is still working, stop it first");
        return;
    }
    editor_view.agent.reset(editor);
    focus(compositor, editor);
}

/// Sends the message that was written.
pub fn send(compositor: &mut Compositor, editor: &mut Editor) {
    if let Some(editor_view) = compositor.find::<EditorView>() {
        editor_view.agent.send(editor);
    }
}

pub fn stop(compositor: &mut Compositor, editor: &mut Editor) {
    if let Some(editor_view) = compositor.find::<EditorView>() {
        if !editor_view.agent.stop() {
            editor.set_status("The agent isn't working");
        }
    }
}

/// Mentions the selected lines in the message, or the whole file if nothing is selected.
pub fn mention(compositor: &mut Compositor, editor: &mut Editor) {
    let Some(view_id) = editor.tree.focused_split() else {
        return;
    };
    let doc = doc!(editor, &editor.tree.get(view_id).doc);
    let Some(path) = doc.path() else {
        editor.set_error("This buffer isn't a file");
        return;
    };
    let text = doc.text().slice(..);
    let ranges = doc.selection(view_id).ranges();
    let mut mentions = String::new();
    if ranges.iter().all(|range| range.len() <= 1) {
        mentions = message::mention(path, None) + " ";
    } else {
        for range in ranges {
            let (start, end) = range.line_range(text);
            mentions += &message::mention(path, Some(start + 1..=end + 1));
            mentions.push(' ');
        }
    }
    if !focus(compositor, editor) {
        return;
    }
    let (view, doc) = current!(editor);
    let text = doc.text().slice(..);
    let end = line_end_char_index(&text, text.len_lines().saturating_sub(1));
    // before the line break at the end
    let end = if end == text.len_chars() && end > 0 && text.char(end - 1) == '\n' {
        end - 1
    } else {
        end
    };
    if end > 0 && !text.char(end - 1).is_whitespace() {
        mentions.insert(0, ' ');
    }
    let cursor = end + mentions.chars().count();
    let transaction =
        Transaction::change(doc.text(), [(end, end, Some(mentions.into()))].into_iter())
            .with_selection(Selection::point(cursor));
    doc.apply(&transaction, view.id);
}

/// Opens a popup that asks whether the agent may use a tool.
pub fn ask_permission(compositor: &mut Compositor, editor: &mut Editor) {
    let Some(editor_view) = compositor.find::<EditorView>() else {
        return;
    };
    if let Some(popup) = editor_view.agent.ask_permission(editor) {
        compositor.replace_or_push(permission::ID, popup);
    }
}

/// Opens a picker with the options of the session, or with the values of only one of them.
pub fn pick_option(compositor: &mut Compositor, editor: &mut Editor, id: Option<&str>) {
    struct Item {
        option: ConfigOption,
        choice: ConfigChoice,
    }

    let Some(editor_view) = compositor.find::<EditorView>() else {
        return;
    };
    let session = editor_view.agent.session.as_ref();
    let options = session.map_or(&[][..], |session| &session.options);
    let items: Vec<_> = options
        .iter()
        .filter(|option| id.is_none_or(|id| option.id == id))
        .flat_map(|option| {
            option.choices().map(|choice| Item {
                option: option.clone(),
                choice: choice.clone(),
            })
        })
        .collect();
    if items.is_empty() {
        editor.set_error("There are no options, as no agent is ready");
        return;
    }
    let columns = [
        PickerColumn::new("option", |item: &Item, _: &()| {
            item.option.name.as_str().into()
        }),
        PickerColumn::new("value", |item: &Item, _: &()| {
            let is_current = item.option.is_current(&item.choice);
            let mark = if is_current { " *" } else { "" };
            format!("{}{mark}", item.choice.name).into()
        }),
        PickerColumn::new("description", |item: &Item, _: &()| {
            item.choice
                .description
                .as_deref()
                .unwrap_or_default()
                .into()
        }),
    ];
    let picker = Picker::new(columns, 1, items, (), |cx, item, _| {
        let (id, value) = (item.option.id.clone(), item.choice.value.clone());
        cx.jobs
            .after_event
            .push(Box::new(move |editor, compositor| {
                if let Some(editor_view) = compositor.find::<EditorView>() {
                    editor_view.agent.set_option(editor, &id, &value);
                }
            }));
    });
    compositor.push(Box::new(overlaid(picker)));
}

/// The requests to the agent that it hasn't answered yet.
enum Request {
    Initialize,
    NewSession,
    Prompt,
    SetOption(String),
}

struct PendingPermission {
    /// The id of the agent's request.
    id: Value,
    request: PermissionRequest,
}

/// A running agent.
struct Session {
    client: Client,
    requests: HashMap<u64, Request>,
    directory: PathBuf,
    /// What the agent calls itself.
    name: String,
    /// Not there until the agent is ready.
    id: Option<String>,
    options: Vec<ConfigOption>,
    commands: Vec<Command>,
    /// A message that was sent before the agent was ready.
    unsent: Option<Vec<Value>>,
    /// Whether it works on an answer.
    is_running: bool,
    permissions: VecDeque<PendingPermission>,
    /// The number of tokens in the context window, and how many fit into it.
    usage: Option<(u64, u64)>,
}

impl Session {
    fn start(editor: &Editor) -> std::io::Result<Self> {
        let directory = helix_stdx::env::current_working_dir();
        let client = Client::spawn(&editor.config().agent.command, &directory)?;
        let mut session = Self {
            client,
            requests: HashMap::new(),
            directory,
            name: "Agent".into(),
            id: None,
            options: Vec::new(),
            commands: Vec::new(),
            unsent: None,
            is_running: false,
            permissions: VecDeque::new(),
            usage: None,
        };
        let params = json!({
            "protocolVersion": protocol::VERSION,
            "clientCapabilities": {},
            "clientInfo": {
                "name": "helix",
                "title": "Helix",
                "version": helix_loader::VERSION_AND_GIT_HASH,
            },
        });
        session.request(Request::Initialize, "initialize", params);
        Ok(session)
    }

    fn request(&mut self, request: Request, method: &str, params: Value) {
        let id = self.client.request(method, params);
        self.requests.insert(id, request);
    }

    fn prompt(&mut self, content: Vec<Value>) {
        self.is_running = true;
        match &self.id {
            Some(id) => {
                let params = json!({ "sessionId": id, "prompt": content });
                self.request(Request::Prompt, "session/prompt", params);
            }
            None => self.unsent = Some(content),
        }
    }

    fn set_option(&mut self, option: &str, value: &str) {
        let params = json!({ "sessionId": self.id, "configId": option, "value": value });
        let request = Request::SetOption(option.into());
        self.request(request, "session/set_config_option", params);
    }

    /// What the agent does and what can be done about it, for the statusline of the conversation.
    fn state(&self) -> String {
        let state = if !self.permissions.is_empty() {
            "asks for permission, Enter in normal mode answers"
        } else if self.is_running {
            "working, Ctrl-c stops"
        } else if self.id.is_none() {
            "starting"
        } else {
            "/ for commands and settings, @ for files"
        };
        format!("{} | {state}", self.name)
    }

    /// The settings that matter most and how full the context is, for the statusline of the message.
    fn settings(&self) -> String {
        let mut parts = Vec::new();
        for category in ["mode", "model", "thought_level"] {
            let is_category = |option: &&ConfigOption| option.category.as_deref() == Some(category);
            let option = self.options.iter().find(is_category);
            let Some((option, choice)) =
                option.and_then(|option| Some((option, option.current()?)))
            else {
                continue;
            };
            let is_default = choice.value == "default";
            match category {
                "thought_level" if is_default => (),
                "thought_level" => parts.push(format!("{} {}", option.name, choice.name)),
                // the description says which one that is
                "model" if is_default => {
                    let description = choice.description.as_deref().unwrap_or(&choice.name);
                    let name = description.split('·').next().unwrap_or_default();
                    parts.push(name.trim().into());
                }
                _ => parts.push(choice.name.clone()),
            }
        }
        // it's the first one to get cut off if there isn't enough room otherwise
        if let Some((used, size)) = self.usage {
            let percent = (used * 100).checked_div(size).unwrap_or(0);
            let (used, size) = (format_tokens(used), format_tokens(size));
            parts.insert(
                parts.len().min(1),
                format!("context {used}/{size} ({percent}%)"),
            );
        }
        if parts.is_empty() {
            return "Message".into();
        }
        parts.join(" | ")
    }
}

/// Shortens a number of tokens like `24k`.
fn format_tokens(tokens: u64) -> String {
    match tokens {
        0..1_000 => tokens.to_string(),
        1_000..1_000_000 => format!("{}k", tokens / 1_000),
        _ if tokens % 1_000_000 < 100_000 => format!("{}M", tokens / 1_000_000),
        _ => format!("{:.1}M", tokens as f64 / 1_000_000.0),
    }
}

/// The view and document of the conversation, and of the message.
#[derive(Debug, Clone, Copy)]
struct Panes {
    transcript: (ViewId, DocumentId),
    prompt: (ViewId, DocumentId),
}

pub struct Agent {
    /// Not there before the agent is started, and after it ended.
    session: Option<Session>,
    transcript: Transcript,
    /// Not there while the pane is hidden.
    panes: Option<Panes>,
    /// What was written when the pane was open.
    draft: Rope,
    files: Files,
    /// Files with unsaved changes that were changed on the disk, and when, so that this is only
    /// reported once.
    conflicts: HashMap<DocumentId, SystemTime>,
}

impl Default for Agent {
    fn default() -> Self {
        Self {
            session: None,
            transcript: Transcript::default(),
            panes: None,
            draft: Rope::from("\n"),
            files: Files::default(),
            conflicts: HashMap::new(),
        }
    }
}

impl Agent {
    /// Shows the pane, and starts the agent if it doesn't run.
    fn open(&mut self, editor: &mut Editor) -> Option<Panes> {
        self.sync(editor);
        if self.session.is_none() {
            // Projects can have hooks that the agent runs.
            let trust = editor.workspace_trust.query_current(TrustQuery::Agent);
            if !trust.is_trusted() {
                editor.set_error(TRUST_HINT);
                return None;
            }
            match Session::start(editor) {
                Ok(session) => {
                    if !self.transcript.is_empty() {
                        self.transcript.push_notice(
                            "This is a new conversation, the agent doesn't know what is above.",
                        );
                    }
                    self.session = Some(session);
                }
                Err(err) => {
                    let command = editor.config().agent.command.join(" ");
                    editor.set_error(format!(
                        "Unable to start `{command}`: {err}. To install it: {INSTALL_HINT}"
                    ));
                    return None;
                }
            }
        }
        if self.panes.is_none() {
            let [transcript, prompt] = editor.open_agent_panes("Agent".into(), self.draft.clone());
            self.panes = Some(Panes { transcript, prompt });
            self.transcript.forget_shown();
            let end = self.draft.len_chars().saturating_sub(1);
            doc_mut!(editor, &prompt.1).set_selection(prompt.0, Selection::point(end));
            self.sync(editor);
        }
        let panes = self.panes?;
        let tree = &editor.tree;
        if tree.is_visible(panes.transcript.0) && tree.is_visible(panes.prompt.0) {
            Some(panes)
        } else {
            hide(editor);
            editor.set_error("Not enough room for the agent");
            None
        }
    }

    fn is_running(&self) -> bool {
        let session = self.session.as_ref();
        session.is_some_and(|session| session.is_running)
    }

    /// Ends the agent and forgets the conversation, but not the message that is being written.
    fn reset(&mut self, editor: &mut Editor) {
        self.session = None;
        self.transcript = Transcript::default();
        self.conflicts.clear();
        // the next conversation gets new documents
        self.save_draft(editor);
        hide(editor);
        self.panes = None;
    }

    /// Remembers what was written in case the pane gets closed.
    pub fn save_draft(&mut self, editor: &Editor) {
        if let Some(doc) = self.panes.and_then(|panes| editor.document(panes.prompt.1)) {
            self.draft = doc.text().clone();
        }
    }

    fn is_focused(&self, editor: &Editor) -> bool {
        self.panes.is_some_and(|panes| {
            let focus = editor.tree.focus;
            focus == panes.transcript.0 || focus == panes.prompt.0
        })
    }

    fn is_prompt_focused(&self, editor: &Editor) -> bool {
        self.panes
            .is_some_and(|panes| editor.tree.focus == panes.prompt.0)
    }

    /// Follows what was done in the editor and by the agent since the last call.
    pub fn sync(&mut self, editor: &mut Editor) {
        self.save_draft(editor);
        if let Some(panes) = self.panes {
            let transcript = editor.tree.docked(DockKind::Agent);
            let prompt = editor.tree.docked(DockKind::AgentPrompt);
            if (transcript, prompt) != (Some(panes.transcript.0), Some(panes.prompt.0)) {
                // one doesn't make sense without the other
                hide(editor);
                self.panes = None;
            }
        }
        while let Some(message) = self
            .session
            .as_mut()
            .and_then(|session| session.client.next_message())
        {
            self.handle_message(editor, message);
        }

        let Some(panes) = self.panes else {
            return;
        };
        let (state, settings) = match &self.session {
            Some(session) => (session.state(), session.settings()),
            None => ("Agent | ended".into(), "Message".into()),
        };
        for (doc_id, name) in [(panes.transcript.1, state), (panes.prompt.1, settings)] {
            if let Some(pane) = &mut doc_mut!(editor, &doc_id).pane {
                pane.name = name;
            }
        }
        let transcript = doc_mut!(editor, &panes.transcript.1);
        let is_edited = transcript.take_rejected_edit();
        // commands that would go on to insert mode
        if editor.mode == Mode::Insert && editor.tree.focus == panes.transcript.0 {
            editor.mode = Mode::Normal;
        }
        if is_edited {
            editor.set_error("The conversation can't be edited, i writes a message");
        }
        self.update_document(editor, panes.transcript);
    }

    /// Brings the document with the conversation up to date. It follows new output for as long as
    /// the cursor is at the end.
    fn update_document(&mut self, editor: &mut Editor, (view_id, doc_id): (ViewId, DocumentId)) {
        if !self.transcript.is_changed() {
            return;
        }
        let changes = self.transcript.take_changes();
        let styles = self.transcript.styles(&editor.theme);
        let is_selecting = editor.mode == Mode::Select && editor.tree.focus == view_id;
        let view = view_mut!(editor, view_id);
        let doc = doc_mut!(editor, &doc_id);
        let text = doc.text();
        let last_line = text.char_to_line(text.len_chars().saturating_sub(1));
        let selection = doc.selection(view_id);
        let is_following = !is_selecting
            && selection.len() == 1
            && selection.primary().len() <= 1
            && selection.primary().cursor_line(text.slice(..)) >= last_line;
        doc.update_output(view, changes, styles);
        if is_following {
            let end = doc.text().len_chars().saturating_sub(1);
            doc.set_selection(view_id, Selection::point(end));
            view.ensure_cursor_in_view(doc, 0);
        }
    }

    /// Goes to the end of the conversation, and follows it from there.
    fn follow(&self, editor: &mut Editor) {
        if let Some(panes) = self.panes {
            let (view_id, doc_id) = panes.transcript;
            let view = view_mut!(editor, view_id);
            let doc = doc_mut!(editor, &doc_id);
            let end = doc.text().len_chars().saturating_sub(1);
            doc.set_selection(view_id, Selection::point(end));
            view.ensure_cursor_in_view(doc, 0);
        }
    }

    fn handle_message(&mut self, editor: &mut Editor, message: Message) {
        let Some(session) = &mut self.session else {
            return;
        };
        match message {
            Message::Response { id, result } => {
                let Some(request) = session.requests.remove(&id) else {
                    return;
                };
                self.handle_response(editor, request, result);
            }
            Message::Notification { method, params } => {
                if method != "session/update" {
                    return;
                }
                match SessionUpdate::deserialize(params) {
                    Ok(update) => {
                        if session.id.as_ref() == Some(&update.session_id) {
                            self.handle_update(editor, update.update);
                        }
                    }
                    Err(err) => log::warn!("invalid update from the agent: {err}"),
                }
            }
            Message::Request { id, method, params } => {
                if method != "session/request_permission" {
                    session.client.reject(&id, &method);
                    return;
                }
                let request = PermissionRequest::deserialize(params);
                let request = request.ok().filter(|request| {
                    session.is_running && session.id.as_ref() == Some(&request.session_id)
                });
                let Some(request) = request else {
                    // nobody can be asked about this
                    let outcome = json!({ "outcome": { "outcome": "cancelled" } });
                    session.client.respond(&id, outcome);
                    return;
                };
                let tool_call = request.tool_call.clone();
                let tool_id = tool_call.tool_call_id.clone();
                session
                    .permissions
                    .push_back(PendingPermission { id, request });
                self.transcript.update_tool(tool_call);
                self.transcript.set_waiting(&tool_id, true);
                let keys = if self.is_focused(editor) {
                    "Enter in normal mode"
                } else {
                    "space i p"
                };
                editor.set_status(format!("The agent asks for permission, {keys} answers"));
            }
            Message::Exit(log) => {
                self.session = None;
                self.transcript.end_turn();
                let log = match log.trim() {
                    "" => String::new(),
                    log => format!(":\n{log}"),
                };
                self.transcript.push_error(format!("The agent ended{log}"));
                self.reload_documents(editor);
                editor.set_error("The agent ended");
            }
        }
    }

    fn handle_response(
        &mut self,
        editor: &mut Editor,
        request: Request,
        result: Result<Value, client::Error>,
    ) {
        let Some(session) = &mut self.session else {
            return;
        };
        match (request, result) {
            (Request::Initialize, Ok(result)) => {
                let version = &result["protocolVersion"];
                if version.as_u64() != Some(protocol::VERSION) {
                    self.fail(
                        editor,
                        format!("The agent uses version {version} of the protocol, which isn't supported"),
                    );
                    return;
                }
                let info = &result["agentInfo"];
                let name = info["title"].as_str().or(info["name"].as_str());
                if let Some(name) = name {
                    session.name = name.into();
                }
                let params = json!({ "cwd": session.directory, "mcpServers": [] });
                session.request(Request::NewSession, "session/new", params);
            }
            (Request::NewSession, Ok(result)) => {
                let new = match NewSession::deserialize(result) {
                    Ok(new) => new,
                    Err(err) => {
                        self.fail(editor, format!("Unable to start a session: {err}"));
                        return;
                    }
                };
                session.id = Some(new.session_id);
                session.options = new.config_options.unwrap_or_default();
                for (option, value) in &editor.config().agent.options {
                    session.set_option(option, value);
                }
                if let Some(content) = session.unsent.take() {
                    session.prompt(content);
                }
            }
            (Request::Initialize | Request::NewSession, Err(err)) => {
                let mut text = format!("Unable to start a session: {err}");
                if err.code == client::AUTH_REQUIRED {
                    text = format!("{text}\n{LOGIN_HINT}");
                }
                self.fail(editor, text);
            }
            (Request::Prompt, result) => {
                session.is_running = false;
                session.permissions.clear();
                self.transcript.end_turn();
                match result {
                    Ok(result) => match result["stopReason"].as_str() {
                        Some("end_turn") | None => (),
                        Some("cancelled") => self.transcript.push_notice("Stopped."),
                        Some("max_tokens") => self
                            .transcript
                            .push_notice("The answer is cut off, it reached the limit of tokens."),
                        Some(reason) => self
                            .transcript
                            .push_notice(format!("The agent stopped: {reason}")),
                    },
                    Err(err) => {
                        let mut text = err.to_string();
                        if err.code == client::AUTH_REQUIRED {
                            text = format!("{text}\n{LOGIN_HINT}");
                        }
                        self.transcript.push_error(text);
                    }
                }
                if !self.is_focused(editor) {
                    editor.set_status("The agent is done");
                }
                self.reload_documents(editor);
            }
            (Request::SetOption(id), Ok(mut result)) => {
                if let Ok(options) = Vec::deserialize(result["configOptions"].take()) {
                    session.options = options;
                }
                let option = session.options.iter().find(|option| option.id == id);
                if let Some((option, choice)) = option.and_then(|o| Some((o, o.current()?))) {
                    editor.set_status(format!("{}: {}", option.name, choice.name));
                }
            }
            (Request::SetOption(option), Err(err)) => {
                editor.set_error(format!("Unable to set {option}: {err}"));
            }
        }
    }

    /// Ends an agent that can't be used.
    fn fail(&mut self, editor: &mut Editor, text: String) {
        self.session = None;
        self.transcript.push_error(text);
        editor.set_error("Unable to use the agent, its pane says why");
    }

    fn handle_update(&mut self, editor: &mut Editor, update: Update) {
        let Some(session) = &mut self.session else {
            return;
        };
        match update {
            Update::AgentMessageChunk {
                content,
                message_id,
            } => self.transcript.push_message(content, message_id),
            Update::AgentThoughtChunk {
                content,
                message_id,
            } => self.transcript.push_thought(content, message_id),
            Update::ToolCall(tool) | Update::ToolCallUpdate(tool) => {
                if self.transcript.update_tool(tool) {
                    self.reload_documents(editor);
                }
            }
            Update::Plan { entries } => self.transcript.set_plan(entries),
            Update::ConfigOptionUpdate { config_options } => session.options = config_options,
            Update::UsageUpdate { used, size } => {
                session.usage = Some((used, size));
            }
            Update::AvailableCommandsUpdate { available_commands } => {
                session.commands = available_commands;
            }
            Update::Other => (),
        }
    }

    /// Shows what the agent changed in files that are open. Changes that aren't saved are kept.
    fn reload_documents(&mut self, editor: &mut Editor) {
        let documents = editor.documents();
        let changed: Vec<_> = documents
            .filter_map(|doc| Some((doc.id(), doc.is_modified(), doc.changed_on_disk()?)))
            .collect();
        for (doc_id, is_modified, time) in changed {
            if !is_modified {
                if let Err(err) = reload_document(editor, doc_id) {
                    editor.set_error(format!("Unable to reload a file: {err}"));
                }
            } else if self.conflicts.insert(doc_id, time) != Some(time) {
                let name = doc!(editor, &doc_id).display_name().into_owned();
                let text =
                    format!("{name} was changed on the disk, but the buffer has unsaved changes");
                self.transcript.push_error(text.clone());
                editor.set_error(text);
            }
        }
    }

    fn send(&mut self, editor: &mut Editor) {
        let Some(panes) = self.panes else {
            return;
        };
        let doc = doc!(editor, &panes.prompt.1);
        let text = doc.text().to_string();
        if text.trim().is_empty() {
            return;
        }
        if self.run_command(editor, text.trim()) {
            self.clear_message(editor, panes.prompt);
            return;
        }
        if let Some(session) = &self.session {
            if !session.permissions.is_empty() {
                editor.set_error("The agent waits for permission, Enter in normal mode answers");
                return;
            }
            if session.is_running {
                editor.set_error("The agent is still working, Ctrl-c stops it");
                return;
            }
        } else if self.open(editor).is_none() {
            return;
        }
        let content = message::content(editor, text.trim());
        let Some(session) = &mut self.session else {
            return;
        };
        session.prompt(content);
        self.transcript.push_user(text);

        self.clear_message(editor, panes.prompt);
        self.follow(editor);

        let is_unsaved = |doc: &&helix_view::Document| doc.path().is_some() && doc.is_modified();
        let unsaved = editor.documents().filter(is_unsaved).count();
        if unsaved > 0 {
            editor.set_status(format!(
                "The agent doesn't see the unsaved changes in {unsaved} buffer{}",
                if unsaved == 1 { "" } else { "s" }
            ));
        }
    }

    /// Empties the message after it was sent.
    fn clear_message(&self, editor: &mut Editor, (view_id, doc_id): (ViewId, DocumentId)) {
        let view = view_mut!(editor, view_id);
        let doc = doc_mut!(editor, &doc_id);
        // undo gets the message back
        doc.append_changes_to_history(view);
        let all = (0, doc.text().len_chars(), Some("\n".into()));
        let transaction =
            Transaction::change(doc.text(), [all].into_iter()).with_selection(Selection::point(0));
        doc.apply(&transaction, view.id);
        doc.append_changes_to_history(view);
        view.ensure_cursor_in_view(doc, 0);
    }

    /// Handles the commands that Helix has itself. Returns `false` if the message is for the agent.
    fn run_command(&mut self, editor: &mut Editor, text: &str) -> bool {
        let Some(command) = text.strip_prefix('/') else {
            return false;
        };
        let (name, value) = command
            .split_once(char::is_whitespace)
            .unwrap_or((command, ""));
        let value = value.trim();
        if name == CLEAR_COMMAND && value.is_empty() {
            job::dispatch_blocking(|editor, compositor| new_session(compositor, editor));
            return true;
        }
        let options = self.session.as_ref().map(|session| &session.options);
        let Some(option) =
            options.and_then(|options| options.iter().find(|option| option.id == name))
        else {
            return false;
        };
        if value.is_empty() {
            let id = option.id.clone();
            job::dispatch_blocking(move |editor, compositor| {
                pick_option(compositor, editor, Some(&id))
            });
            return true;
        }
        let choice = option.choices().find(|choice| {
            choice.value.eq_ignore_ascii_case(value) || choice.name.eq_ignore_ascii_case(value)
        });
        // the agent may know more values than it tells
        let Some(choice) = choice else {
            return false;
        };
        let (id, value) = (option.id.clone(), choice.value.clone());
        self.set_option(editor, &id, &value);
        true
    }

    /// Goes to the next mode, like Claude Code does. This never ends up in one that allows
    /// everything.
    fn cycle_mode(&mut self, editor: &mut Editor) {
        let options = self.session.as_ref().map(|session| &session.options);
        let mode = options.and_then(|options| {
            let is_mode = |option: &&ConfigOption| option.category.as_deref() == Some("mode");
            options.iter().find(is_mode)
        });
        let Some(mode) = mode else {
            editor.set_error("The agent isn't ready");
            return;
        };
        let (before, after): (Vec<_>, Vec<_>) = {
            let choices: Vec<_> = mode.choices().collect();
            let current = choices.iter().position(|choice| mode.is_current(choice));
            let (before, after) = choices.split_at(current.map_or(0, |index| index + 1));
            (before.to_vec(), after.to_vec())
        };
        let next = after
            .into_iter()
            .chain(before)
            .find(|choice| !choice.value.to_lowercase().contains("bypass"));
        if let Some(next) = next {
            let (id, value) = (mode.id.clone(), next.value.clone());
            self.set_option(editor, &id, &value);
        }
    }

    /// Returns `false` if there is nothing to stop.
    fn stop(&mut self) -> bool {
        let Some(session) = self.session.as_mut().filter(|session| session.is_running) else {
            return false;
        };
        for permission in session.permissions.drain(..) {
            let outcome = json!({ "outcome": { "outcome": "cancelled" } });
            session.client.respond(&permission.id, outcome);
            let tool_id = &permission.request.tool_call.tool_call_id;
            self.transcript.set_waiting(tool_id, false);
        }
        if let Some(id) = &session.id {
            // the answer to the prompt says when it stopped
            session
                .client
                .notify("session/cancel", json!({ "sessionId": id }));
        } else {
            session.unsent = None;
            session.is_running = false;
            self.transcript.push_notice("Stopped.");
        }
        true
    }

    fn set_option(&mut self, editor: &mut Editor, option: &str, value: &str) {
        match &mut self.session {
            Some(session) if session.id.is_some() => session.set_option(option, value),
            _ => editor.set_error("The agent isn't ready"),
        }
    }

    /// Shows the first tool call that waits for the user, and returns the popup for the answer.
    fn ask_permission(&mut self, editor: &mut Editor) -> Option<Permission> {
        self.sync(editor);
        let permissions = self.session.as_ref().map(|session| &session.permissions);
        if permissions.is_none_or(|permissions| permissions.is_empty()) {
            editor.set_status("The agent doesn't wait for permission");
            return None;
        }
        // it has to be visible what is allowed
        let panes = self.open(editor)?;
        let permission = self.session.as_ref()?.permissions.front()?;
        let (view_id, doc_id) = panes.transcript;
        let start = self
            .transcript
            .tool_start(&permission.request.tool_call.tool_call_id)?;
        if editor.tree.focus != view_id {
            editor.focus(view_id);
            let view = view_mut!(editor, view_id);
            let doc = doc_mut!(editor, &doc_id);
            doc.set_selection(view_id, Selection::point(start));
            align_view(doc, view, Align::Top);
        }
        let area = editor.tree.get(panes.prompt.0).area;
        let options = permission.request.options.clone();
        Some(Permission::new(permission.id.clone(), options, area))
    }

    /// Answers a request for permission.
    fn answer(&mut self, editor: &mut Editor, request: &Value, option: &str) {
        let permissions = self.session.as_mut().map(|session| {
            let permissions = session.permissions.iter();
            let mut ids = permissions.map(|permission| &permission.id);
            (ids.position(|id| id == request), session)
        });
        let Some((Some(index), session)) = permissions else {
            editor.set_status("The agent doesn't wait for this anymore");
            return;
        };
        let permission = session.permissions.remove(index).unwrap();
        let outcome = json!({ "outcome": { "outcome": "selected", "optionId": option } });
        session.client.respond(&permission.id, outcome);
        let is_last = session.permissions.is_empty();
        self.transcript
            .set_waiting(&permission.request.tool_call.tool_call_id, false);
        if is_last {
            self.follow(editor);
        }
    }

    /// Whether Enter sends the message right now although this is insert mode.
    pub fn sends_with_enter(&self, editor: &Editor) -> bool {
        let is_enabled = editor.config().agent.enter_sends;
        is_enabled && editor.mode == Mode::Insert && self.is_prompt_focused(editor)
    }

    /// Handles the keys that are special in every mode or in insert mode.
    pub fn handle_special_key(&mut self, editor: &mut Editor, key: KeyEvent) -> bool {
        match key {
            ctrl!('c') if self.is_focused(editor) => self.stop(),
            shift!(Tab) if self.is_prompt_focused(editor) => {
                self.cycle_mode(editor);
                true
            }
            key!(Enter) if self.sends_with_enter(editor) => {
                self.send(editor);
                true
            }
            _ => false,
        }
    }

    /// Handles keys in normal mode that aren't mapped to anything.
    pub fn handle_key(&mut self, cx: &mut commands::Context, key: KeyEvent) -> bool {
        if key != key!(Enter) || !self.is_focused(cx.editor) {
            return false;
        }
        let session = self.session.as_ref();
        if session.is_some_and(|session| !session.permissions.is_empty()) {
            cx.callback.push(Box::new(|compositor, cx| {
                ask_permission(compositor, cx.editor)
            }));
        } else if self.is_prompt_focused(cx.editor) {
            self.send(cx.editor);
        } else {
            self.open_location(cx.editor);
        }
        true
    }

    /// Opens the file that the tool call below the cursor is about.
    fn open_location(&self, editor: &mut Editor) {
        let (view, doc) = current_ref!(editor);
        let text = doc.text().slice(..);
        let cursor = doc.selection(view.id).primary().cursor(text);
        let Some(location) = self.transcript.location_at(cursor) else {
            editor.set_status("There is no file to open here");
            return;
        };
        if let Err(err) = editor.open(&location.path, Action::Replace) {
            editor.set_error(format!("Unable to open the file: {err}"));
            return;
        }
        if let Some(line) = location.line {
            let (view, doc) = current!(editor);
            let text = doc.text().slice(..);
            let line = line
                .saturating_sub(1)
                .min(text.len_lines().saturating_sub(1));
            let start = text.line_to_char(line);
            doc.set_selection(view.id, Selection::point(start));
            align_view(doc, view, Align::Center);
        }
    }

    /// Called before a command is executed. Returns whether it was handled.
    pub fn handle_command(&mut self, editor: &mut Editor, command: &str) -> bool {
        if !self.is_focused(editor) {
            return false;
        }
        match command {
            "hsplit" | "vsplit" => {
                editor.set_error("The agent can't be split");
                true
            }
            "insert_mode"
            | "append_mode"
            | "insert_at_line_start"
            | "insert_at_line_end"
            | "open_below"
            | "open_above"
            | "change_selection"
            | "change_selection_noyank"
                if !self.is_prompt_focused(editor) =>
            {
                if let Some(panes) = self.panes {
                    editor.focus(panes.prompt.0);
                    editor.mode = Mode::Insert;
                }
                true
            }
            _ => false,
        }
    }
}
