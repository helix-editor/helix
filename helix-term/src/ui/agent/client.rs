//! Runs an agent and exchanges JSON-RPC messages with it, one per line.

use std::{
    collections::VecDeque,
    io,
    path::Path,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::mpsc,
};

/// How long the agent may take to end after its input was closed.
const EXIT_TIMEOUT: Duration = Duration::from_secs(3);
/// How many of the last lines of the agent's log are shown if it ends.
const LOG_LINES: usize = 5;

/// The code of the error for a method that isn't supported.
const METHOD_NOT_FOUND: i64 = -32601;

/// The agent needs the user to log in.
pub const AUTH_REQUIRED: i64 = -32000;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Error {
    #[serde(default)]
    pub code: i64,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub data: Value,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&self.message)?;
        // "Internal error" alone doesn't help anyone
        let details = self.data.get("details").unwrap_or(&self.data);
        match details {
            Value::String(details) if *details != self.message => write!(f, ": {details}"),
            _ => Ok(()),
        }
    }
}

#[derive(Debug)]
pub enum Message {
    Response {
        id: u64,
        result: Result<Value, Error>,
    },
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    /// The agent ended, with the end of its log.
    Exit(String),
}

fn parse(line: &str) -> Option<Message> {
    let mut message: Value = serde_json::from_str(line).ok()?;
    let fields = message.as_object_mut()?;
    let id = fields.remove("id").filter(|id| !id.is_null());
    let params = fields.remove("params").unwrap_or_default();
    if let Some(Value::String(method)) = fields.remove("method") {
        return Some(match id {
            Some(id) => Message::Request { id, method, params },
            None => Message::Notification { method, params },
        });
    }
    let result = match fields.remove("error") {
        Some(error) => Err(serde_json::from_value(error).ok()?),
        None => Ok(fields.remove("result").unwrap_or_default()),
    };
    let id = id?.as_u64()?;
    Some(Message::Response { id, result })
}

/// The agent ends when this is dropped.
pub struct Client {
    input: mpsc::UnboundedSender<Value>,
    messages: mpsc::UnboundedReceiver<Message>,
    last_id: u64,
}

impl Client {
    pub fn spawn(command: &[String], directory: &Path) -> io::Result<Self> {
        let (program, args) = command
            .split_first()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no command is set"))?;
        // this also finds scripts on Windows
        let program = helix_stdx::env::which(program).map_err(io::Error::other)?;
        let mut child = Command::new(program)
            .args(args)
            .current_dir(directory)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;
        let mut stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();

        let (input, mut outgoing) = mpsc::unbounded_channel::<Value>();
        let (incoming, messages) = mpsc::unbounded_channel();
        let request_redraw = helix_event::redraw_requester();
        let log = Arc::new(Mutex::new(VecDeque::new()));

        let log_reader = tokio::spawn({
            let log = log.clone();
            async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    log::info!("agent: {line}");
                    let mut log = log.lock().unwrap();
                    log.push_back(line);
                    if log.len() > LOG_LINES {
                        log.pop_front();
                    }
                }
            }
        });
        tokio::spawn(async move {
            while let Some(message) = outgoing.recv().await {
                let line = format!("{message}\n");
                if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                    break;
                }
            }
            // closing the input tells the agent to end
            drop(stdin);
            if tokio::time::timeout(EXIT_TIMEOUT, child.wait())
                .await
                .is_err()
            {
                let _ = child.kill().await;
            }
        });
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let Some(message) = parse(&line) else {
                    log::warn!("the agent sent something that isn't a message: {line}");
                    continue;
                };
                if incoming.send(message).is_err() {
                    return;
                }
                request_redraw();
            }
            // what it wrote last may explain why it ended
            let _ = tokio::time::timeout(Duration::from_secs(1), log_reader).await;
            let log = Vec::from(std::mem::take(&mut *log.lock().unwrap())).join("\n");
            let _ = incoming.send(Message::Exit(log));
            request_redraw();
        });
        Ok(Self {
            input,
            messages,
            last_id: 0,
        })
    }

    pub fn next_message(&mut self) -> Option<Message> {
        self.messages.try_recv().ok()
    }

    fn send(&self, message: Value) {
        // the end of the agent is noticed when reading from it
        let _ = self.input.send(message);
    }

    /// Returns the id that the response will have.
    pub fn request(&mut self, method: &str, params: Value) -> u64 {
        self.last_id += 1;
        let id = self.last_id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    pub fn notify(&self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    pub fn respond(&self, id: &Value, result: Value) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    pub fn reject(&self, id: &Value, method: &str) {
        let message = format!("{method} isn't supported");
        let error = json!({ "code": METHOD_NOT_FOUND, "message": message });
        self.send(json!({ "jsonrpc": "2.0", "id": id, "error": error }));
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn messages() {
        assert!(matches!(
            parse(r#"{"jsonrpc":"2.0","id":3,"result":{"a":1}}"#),
            Some(Message::Response { id: 3, result: Ok(value) }) if value == json!({"a": 1})
        ));
        assert!(matches!(
            parse(r#"{"jsonrpc":"2.0","id":"x","method":"m"}"#),
            Some(Message::Request { id, method, .. }) if id == "x" && method == "m"
        ));
        assert!(matches!(
            parse(r#"{"jsonrpc":"2.0","method":"m","params":[1]}"#),
            Some(Message::Notification { params, .. }) if params == json!([1])
        ));
        for line in ["", "text", "[]", "{}", r#"{"id":null,"result":1}"#] {
            assert!(parse(line).is_none(), "{line}");
        }

        for (error, text) in [
            (r#"{"code":1,"message":"a"}"#, "a"),
            (r#"{"code":1,"message":"a","data":"b"}"#, "a: b"),
            (r#"{"code":1,"message":"a","data":{"details":"b"}}"#, "a: b"),
            (r#"{"code":1,"message":"a","data":"a"}"#, "a"),
        ] {
            let error: Error = serde_json::from_str(error).unwrap();
            assert_eq!(error.to_string(), text);
        }
    }
}
