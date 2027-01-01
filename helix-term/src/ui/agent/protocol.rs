//! The parts of the Agent Client Protocol that are used. What isn't known here is ignored, as
//! agents may be newer.
//!
//! <https://agentclientprotocol.com/protocol/v1/overview>

use std::path::PathBuf;

use serde::Deserialize;
use serde_json::Value;

pub const VERSION: u64 = 1;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionUpdate {
    pub session_id: String,
    pub update: Update,
}

#[derive(Debug, Deserialize)]
#[serde(
    tag = "sessionUpdate",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
// the names come from the protocol
#[allow(clippy::enum_variant_names)]
pub enum Update {
    AgentMessageChunk {
        content: ContentBlock,
        message_id: Option<String>,
    },
    AgentThoughtChunk {
        content: ContentBlock,
        message_id: Option<String>,
    },
    ToolCall(ToolCall),
    ToolCallUpdate(ToolCall),
    Plan {
        entries: Vec<PlanEntry>,
    },
    AvailableCommandsUpdate {
        available_commands: Vec<Command>,
    },
    ConfigOptionUpdate {
        config_options: Vec<ConfigOption>,
    },
    UsageUpdate {
        used: u64,
        size: u64,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContentBlock {
    Text {
        text: String,
    },
    ResourceLink {
        uri: String,
    },
    #[serde(other)]
    Other,
}

impl ContentBlock {
    pub fn into_text(self) -> String {
        match self {
            Self::Text { text } => text,
            Self::ResourceLink { uri } => uri,
            Self::Other => "[content that can't be shown]".into(),
        }
    }
}

/// A tool call or what changed about it.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    pub tool_call_id: String,
    pub title: Option<String>,
    pub kind: Option<ToolKind>,
    pub status: Option<ToolStatus>,
    pub content: Option<Vec<ToolContent>>,
    pub locations: Option<Vec<Location>>,
    pub raw_input: Option<Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    Read,
    Edit,
    Delete,
    Move,
    Search,
    Execute,
    Think,
    Fetch,
    SwitchMode,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Completed,
    Failed,
    /// Pending or in progress.
    #[serde(other)]
    Unfinished,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ToolContent {
    Content {
        content: ContentBlock,
    },
    Diff {
        path: PathBuf,
        old_text: Option<String>,
        new_text: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Location {
    pub path: PathBuf,
    /// Starts at 1.
    pub line: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub struct PlanEntry {
    pub content: String,
    pub status: PlanStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatus {
    Completed,
    InProgress,
    #[serde(other)]
    Pending,
}

/// A command that a message can start with, after a `/`.
#[derive(Debug, Clone, Deserialize)]
pub struct Command {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub input: Option<CommandInput>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CommandInput {
    #[serde(default)]
    pub hint: String,
}

/// A setting of the session, like the model.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigOption {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub category: Option<String>,
    #[serde(default)]
    pub current_value: Value,
    #[serde(default)]
    options: Vec<ConfigChoices>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
enum ConfigChoices {
    Group { options: Vec<ConfigChoice> },
    Choice(ConfigChoice),
}

#[derive(Debug, Clone, Deserialize)]
pub struct ConfigChoice {
    pub value: String,
    pub name: String,
    pub description: Option<String>,
}

impl ConfigOption {
    pub fn choices(&self) -> impl Iterator<Item = &ConfigChoice> {
        self.options.iter().flat_map(|choices| match choices {
            ConfigChoices::Group { options } => options.as_slice(),
            ConfigChoices::Choice(choice) => std::slice::from_ref(choice),
        })
    }

    pub fn current(&self) -> Option<&ConfigChoice> {
        self.choices().find(|choice| self.is_current(choice))
    }

    pub fn is_current(&self, choice: &ConfigChoice) -> bool {
        self.current_value.as_str() == Some(&choice.value)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionRequest {
    pub session_id: String,
    pub tool_call: ToolCall,
    pub options: Vec<PermissionOption>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionOption {
    pub option_id: String,
    pub name: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSession {
    pub session_id: String,
    #[serde(default)]
    pub config_options: Option<Vec<ConfigOption>>,
}
