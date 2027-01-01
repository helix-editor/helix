//! Integration tests of the agent pane. They run `agent.sh`, which answers in its own time, so they
//! wait for what they expect.

#![cfg(all(feature = "integration", unix))]

#[path = "test/helpers.rs"]
#[allow(dead_code)]
mod helpers;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use helix_term::{application::Application, commands::MappableCommand};
use helix_view::{
    current_ref, doc,
    document::Mode,
    editor::AgentPosition,
    input::parse_macro,
    tree::{Direction, DockKind},
    Document,
};
use termina::event::{Event, KeyEvent};
use tokio::sync::mpsc::UnboundedSender;
use tokio_stream::wrappers::UnboundedReceiverStream;

use helpers::*;

const TIMEOUT: Duration = Duration::from_secs(20);

struct Test {
    app: Application,
    keys: UnboundedSender<std::io::Result<Event>>,
    input: UnboundedReceiverStream<std::io::Result<Event>>,
    directory: tempfile::TempDir,
}

impl Test {
    /// Opens a file with the lines `one`, `two` and `three`.
    fn new(configure: impl FnOnce(&mut helix_term::config::Config)) -> anyhow::Result<Self> {
        let directory = tempfile::tempdir()?;
        let file = directory.path().join("file");
        std::fs::write(&file, "one\ntwo\nthree\n")?;

        let mut config = test_config();
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/agent.sh");
        let log = directory.path().join("log");
        config.editor.agent.command = [script, file.to_str().unwrap(), log.to_str().unwrap()]
            .map(String::from)
            .into();
        config.editor.agent.command.insert(0, "sh".into());
        // the tests wait for this after all keys
        config.editor.idle_timeout = Duration::from_millis(20);
        configure(&mut config);

        let (keys, input) = tokio::sync::mpsc::unbounded_channel();
        let app = AppBuilder::new().with_config(config).with_file(file, None);
        Ok(Self {
            app: app.build()?,
            keys,
            input: UnboundedReceiverStream::new(input),
            directory,
        })
    }

    fn file(&self) -> PathBuf {
        self.directory.path().join("file")
    }

    /// What the agent got.
    fn log(&self) -> String {
        std::fs::read_to_string(self.directory.path().join("log")).unwrap_or_default()
    }

    /// Returns whether the editor is still running.
    async fn keys(&mut self, keys: &str) -> bool {
        for key in parse_macro(keys).unwrap() {
            self.keys.send(Ok(Event::Key(KeyEvent::from(key)))).unwrap();
        }
        self.app.editor.reset_idle_timer();
        self.app.event_loop_until_idle(&mut self.input).await
    }

    async fn wait(&mut self, what: &str, is_done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !is_done(self) {
            let text = transcript(&self.app).map(|doc| doc.text().to_string());
            assert!(start.elapsed() < TIMEOUT, "no {what}: {text:?}");
            tokio::time::sleep(Duration::from_millis(5)).await;
            // otherwise this waits for the next event, which may never come
            self.app.editor.reset_idle_timer();
            self.app.event_loop_until_idle(&mut self.input).await;
        }
    }

    /// Waits until the conversation ends with this.
    async fn wait_for(&mut self, text: &str) {
        self.wait(text, |test| {
            let transcript = transcript(&test.app);
            transcript.is_some_and(|doc| doc.text().to_string().ends_with(&format!("{text}\n\n")))
        })
        .await;
    }

    /// Waits for this in the statusline of the message.
    async fn wait_for_settings(&mut self, settings: &str) {
        self.wait(settings, |test| {
            let mut documents = test.app.editor.documents();
            documents.any(|doc| doc.is_agent_prompt() && doc.display_name() == settings)
        })
        .await;
    }

    async fn wait_for_state(&mut self, state: &str) {
        self.wait(state, |test| {
            transcript(&test.app).is_some_and(|doc| doc.display_name().contains(state))
        })
        .await;
    }

    fn has_completion(&self) -> bool {
        let completions = &self.app.editor.handlers.completions;
        !completions.active_completions.is_empty()
    }

    /// Types something and waits until there are completions for it.
    async fn complete(&mut self, keys: &str) {
        self.keys(keys).await;
        self.wait("completions", Self::has_completion).await;
    }

    fn status(&self) -> String {
        let status = self.app.editor.get_status();
        status.map_or_else(String::new, |(text, _)| text.to_string())
    }

    fn message(&self) -> String {
        let doc = self
            .app
            .editor
            .documents()
            .find(|doc| doc.is_agent_prompt());
        doc.expect("the pane is open").text().to_string()
    }

    fn file_text(&self) -> String {
        let doc = self.app.editor.document_by_path(self.file());
        doc.unwrap().text().to_string()
    }

    fn is_writing(&self) -> bool {
        doc!(self.app.editor).is_agent_prompt() && self.app.editor.mode == Mode::Insert
    }

    async fn quit(mut self) -> anyhow::Result<()> {
        assert!(!self.keys("<esc><esc>:qa!<ret>").await);
        let errors = self.app.close().await;
        anyhow::ensure!(errors.is_empty(), "{errors:?}");
        Ok(())
    }
}

fn transcript(app: &Application) -> Option<&Document> {
    app.editor.documents().find(|doc| doc.is_agent())
}

#[tokio::test(flavor = "multi_thread")]
async fn conversation() -> anyhow::Result<()> {
    let mut test = Test::new(|_| ())?;
    test.keys("<space>ii").await;
    assert!(test.is_writing());
    // it isn't ready yet
    test.keys("one<C-j>two<ret>").await;
    assert!(test.is_writing());
    assert_eq!(test.message(), "\n");
    let answer = "> one\n> two\n\nHello there\n\nBye";
    test.wait_for(answer).await;
    test.wait_for_settings("Ask first").await;
    assert!(test
        .log()
        .contains(r#"[{"text":"one\ntwo","type":"text"}]"#));
    // it got an answer to the request for something that isn't supported
    test.wait("error", |test| test.log().contains("-32601"))
        .await;

    // the message is a normal buffer
    test.keys("<esc>u").await;
    assert_eq!(test.message(), "one\ntwo\n");
    test.keys("ggxd<ret>").await;
    test.wait_for(&format!("{answer}\n\n> two\n\nHello there\n\nBye"))
        .await;
    test.keys("<ret>").await;

    // the conversation isn't
    test.keys("<C-w>k").await;
    assert!(doc!(test.app.editor).is_agent());
    test.keys("%d").await;
    assert!(test.status().contains("can't be edited"));
    for insert in ["i", "a", "o", "c"] {
        test.keys(insert).await;
        assert!(test.is_writing(), "{insert}");
        test.keys("<esc><C-w>k").await;
    }
    test.wait_for("Bye").await;

    // both are kept while the pane is hidden
    for hide in ["<space>ii", "<C-w>q", ":q<ret>"] {
        test.keys("idraft<esc>").await;
        test.keys(hide).await;
        assert!(transcript(&test.app).is_none(), "{hide}");
        assert_eq!(test.app.editor.tree.views().count(), 1);
        test.keys("<space>ii").await;
        assert_eq!(test.message().trim(), "draft", "{hide}");
        test.wait_for("Bye").await;
        test.keys("<esc>%d<C-w>k").await;
    }
    test.keys("<space>in").await;
    assert!(test.is_writing());
    assert_eq!(transcript(&test.app).unwrap().text(), "\n");
    test.quit().await
}

#[tokio::test(flavor = "multi_thread")]
async fn permission() -> anyhow::Result<()> {
    const WAITING: &str =
        "? Edit file\nfile\n```diff\n-two\n+2\n```\nEnter in normal mode answers.";
    let mut test = Test::new(|_| ())?;
    test.keys("<space>iiedit<ret>").await;
    test.wait("question", |test| test.status().contains("permission"))
        .await;
    // the path is long if it's outside of the working directory
    let shown = |text: &str, test: &Test| {
        text.replace("\nfile\n", &format!("\n{}\n", test.file().display()))
    };
    let waiting = shown(WAITING, &test);
    test.wait_for(&waiting).await;

    // nothing is answered by accident
    test.keys("1yes<ret>").await;
    assert!(test.status().contains("waits"));
    test.keys("<esc>1y<ret>y<ret><space>9i<esc>").await;
    test.wait_for(&waiting).await;
    assert!(!test.log().contains("optionId"));
    test.keys("<ret>1").await;
    test.wait("change", |test| test.file_text() == "one\n2\nthree\n")
        .await;
    test.wait_for(
        &waiting
            .replace('?', "✓")
            .replace("\nEnter in normal mode answers.", ""),
    )
    .await;

    // goes to the file, where the change can be undone
    test.keys("gg/Edit<ret><ret>").await;
    let (view, doc) = current_ref!(test.app.editor);
    assert_eq!(doc.path().unwrap(), &test.file());
    let text = doc.text().slice(..);
    assert_eq!(doc.selection(view.id).primary().cursor_line(text), 1);
    assert!(!doc.is_modified());
    test.keys("u").await;
    assert_eq!(test.file_text(), "one\ntwo\nthree\n");

    // now there are unsaved changes, which aren't lost
    test.keys("<space>ii<space>ii").await;
    test.keys("<esc>%cedit<ret>").await;
    test.wait_for(&waiting).await;
    test.keys("<esc><C-w>h<space>ip1").await;
    test.wait("conflict", |test| {
        let text = transcript(&test.app).unwrap().text().to_string();
        text.contains("the buffer has unsaved changes")
    })
    .await;
    assert_eq!(test.file_text(), "one\ntwo\nthree\n");

    test.keys("iedit<ret>").await;
    test.wait_for(&waiting).await;
    test.keys("<esc><ret>2").await;
    test.wait("no", |test| test.log().contains(r#""optionId":"no""#))
        .await;
    test.wait_for(
        &waiting
            .replace('?', "✗")
            .replace("\nEnter in normal mode answers.", ""),
    )
    .await;
    test.quit().await
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping() -> anyhow::Result<()> {
    let mut test = Test::new(|_| ())?;
    test.keys("<space>iiwork<ret>").await;
    test.wait_for("> work\n\n… Work").await;
    test.keys("more<ret>").await;
    assert!(test.status().contains("still working"));
    assert_eq!(test.message(), "more\n");
    test.keys("<C-c>").await;
    test.wait_for("> work\n\n- Work\n\nStopped.").await;

    // also while it waits
    test.keys("<esc>%cedit<ret>").await;
    test.wait_for("Enter in normal mode answers.").await;
    test.keys("<esc><C-w>h<space>ic").await;
    test.wait_for("Stopped.").await;
    assert!(test.log().contains(r#"{"outcome":"cancelled"}"#));
    test.keys("<space>ip").await;
    assert!(test.status().contains("doesn't wait"));

    // it says what went wrong
    test.keys("<space>ii<space>iifail<ret>").await;
    test.wait("error", |test| {
        let text = transcript(&test.app).unwrap().text().to_string();
        text.contains("Authentication required\nRun `claude`")
    })
    .await;
    test.keys("crash<ret>").await;
    test.wait_for("The agent ended:\nit broke").await;
    assert!(test.app.editor.is_err());
    // the next message starts it again
    test.keys("hi<ret>").await;
    test.wait_for("> hi\n\nHello there\n\nBye").await;
    test.keys("<esc>:q!<ret>").await;
    assert!(transcript(&test.app).is_none());
    test.keys("<space>ii").await;
    assert_eq!(transcript(&test.app).unwrap().text(), "\n");
    test.quit().await?;

    let mut test = Test::new(|config| {
        config.editor.agent.command = vec!["/does/not/exist".into()];
    })?;
    test.keys("<space>ii").await;
    assert!(test.status().contains("Unable to start `/does/not/exist`"));
    assert!(transcript(&test.app).is_none());
    test.quit().await
}

#[tokio::test(flavor = "multi_thread")]
async fn mentions_and_options() -> anyhow::Result<()> {
    let mut test = Test::new(|config| {
        config.editor.agent.enter_sends = false;
        let options = [("mode".to_string(), "free".to_string())];
        config.editor.agent.options = options.into();
    })?;
    let path = test.file().display().to_string();
    test.keys("<space>ia").await;
    assert!(test.is_writing());
    assert_eq!(test.message(), format!("@{path} \n"));
    test.wait_for_settings("Free").await;

    // unsaved lines are sent like they are in the buffer
    test.keys("<esc><C-w>hjiX<esc>xx<space>iaplease<ret>now")
        .await;
    assert_eq!(
        test.message(),
        format!("@{path} @{path}#L2-3 please\nnow\n")
    );
    test.keys("<esc><ret>").await;
    assert!(test.status().contains("unsaved changes in 1 buffer"));
    test.wait_for("Bye").await;
    let log = test.log();
    assert!(log.contains(&format!(
        r#"{{"text":"one\nXtwo\nthree\n","uri":"file://{path}"}}"#
    )));
    assert!(log.contains(&format!(
        r##"{{"text":"Xtwo\nthree\n","uri":"file://{path}#L2-3"}}"##
    )));
    assert!(log.contains(r#"{"text":" please\nnow","type":"text"}"#));

    // otherwise the agent can read it itself
    test.keys(&format!("<C-w>hu<C-w>iread @{path}!<esc><ret>"))
        .await;
    let link = format!(r#""type":"resource_link","uri":"file://{path}"}},{{"text":"!""#);
    test.wait("link", |test| test.log().contains(&link)).await;

    test.keys("<space>io").await;
    test.keys("Ask<ret>").await;
    test.wait_for_settings("Ask first").await;
    test.quit().await
}

#[tokio::test(flavor = "multi_thread")]
async fn completion() -> anyhow::Result<()> {
    let mut test = Test::new(|_| ())?;
    // there is nothing to complete in normal text
    test.keys("<space>iisome words, me@file").await;
    test.wait_for_state("/ for commands").await;
    assert!(!test.has_completion());

    // the first Enter accepts the command, and the second one sends it
    test.keys("<esc>%c").await;
    test.complete("/cmp").await;
    test.keys("<ret>").await;
    assert_eq!(test.message(), "/compact \n");
    assert!(!test.has_completion());
    test.keys("<ret>").await;
    test.wait_for("> /compact\n\nShorter").await;
    test.wait_for_settings("Ask first | context 24k/1M (2%)")
        .await;

    // it's sent right away if nothing is left to complete
    test.complete("/compact").await;
    test.keys("<ret>").await;
    test.wait_for("> /compact\n\nShorter\n\n> /compact\n\nShorter")
        .await;

    // settings have their values completed, and stay in Helix
    test.complete("/mo").await;
    test.keys("<tab><ret>").await;
    assert_eq!(test.message(), "/mode \n");
    test.complete("fr").await;
    test.keys("<ret><ret>").await;
    test.wait_for_settings("Free | context 24k/1M (2%)").await;
    assert_eq!(test.message(), "\n");
    assert_eq!(test.status(), "Mode: Free");
    test.keys("/mode ask first<ret>").await;
    test.wait_for_settings("Ask first | context 24k/1M (2%)")
        .await;
    test.keys("<S-tab>").await;
    test.wait_for_settings("Free | context 24k/1M (2%)").await;
    // the one that allows everything is left out
    test.keys("<S-tab>").await;
    test.wait_for_settings("Ask first | context 24k/1M (2%)")
        .await;
    test.keys("/mode<ret>").await;
    test.keys("Everything<ret>").await;
    test.wait_for_settings("Everything | context 24k/1M (2%)")
        .await;
    assert!(!test.log().contains("/mode"));

    // it's completed again after something wrong was deleted
    test.complete("see @agent/transcript").await;
    test.keys("xx").await;
    test.wait("end of completions", |test| !test.has_completion())
        .await;
    test.complete("<backspace><backspace>").await;
    test.keys("<ret>").await;
    assert_eq!(test.message(), "see @src/ui/agent/transcript.rs \n");
    test.keys("now<ret>").await;
    test.wait_for("Bye").await;
    assert!(test.log().contains(r#"/transcript.rs"},{"text":" now""#));

    // it starts again
    test.keys("/clear<ret>").await;
    test.wait_for_settings("Ask first").await;
    assert_eq!(transcript(&test.app).unwrap().text(), "\n");
    test.quit().await
}

#[tokio::test(flavor = "multi_thread")]
async fn layout() -> anyhow::Result<()> {
    for position in [AgentPosition::Left, AgentPosition::Right] {
        let mut test = Test::new(|config| {
            config.editor.agent.position = position;
            config.editor.agent.width = 40;
            config.editor.agent.prompt_height = 10;
        })?;
        test.keys("<space>ii<esc>").await;
        let tree = &test.app.editor.tree;
        let split = tree.focused_split().unwrap();
        let prompt = tree.docked(DockKind::AgentPrompt).unwrap();
        let agent = tree.docked(DockKind::Agent).unwrap();
        let areas = [agent, prompt, split].map(|view| tree.get(view).area);
        // the screen has 120 columns and 150 lines, one of them for messages
        assert_eq!(areas[0].height, 139);
        assert_eq!((areas[1].y, areas[1].height), (139, 10));
        assert_eq!((areas[0].width, areas[1].width), (39, 39));
        assert_eq!(areas[0].x, areas[1].x);
        assert_eq!((areas[2].width, areas[2].height), (80, 149));

        let (to, back) = match position {
            AgentPosition::Left => (Direction::Left, Direction::Right),
            AgentPosition::Right => (Direction::Right, Direction::Left),
        };
        for (from, direction, target) in [
            (split, to, Some(agent)),
            (agent, back, Some(split)),
            (prompt, back, Some(split)),
            (agent, Direction::Down, Some(prompt)),
            (prompt, Direction::Up, Some(agent)),
            (prompt, Direction::Down, None),
            (agent, Direction::Up, None),
            (prompt, to, None),
        ] {
            assert_eq!(tree.find_in_direction(from, direction), target);
        }

        // it doesn't keep the editor open
        test.keys("<C-w>w").await;
        assert!(!test.keys(":q<ret>").await);
        test.app.close().await;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn all_commands() -> anyhow::Result<()> {
    let commands: Vec<_> = MappableCommand::STATIC_COMMAND_LIST
        .iter()
        .map(|command| command.name())
        // one stops the process, the other one empties the conversation
        .filter(|name| !["suspend", "agent_new_session"].contains(name))
        .collect();
    let keys: Vec<_> = (0..commands.len() as u32)
        .map(|index| char::from_u32(0x4e00 + index).unwrap())
        .collect();
    let mut bindings = String::new();
    for mode in ["normal", "select"] {
        bindings.push_str(&format!("[keys.{mode}.F2]\n"));
        for (key, command) in keys.iter().zip(&commands) {
            bindings.push_str(&format!("\"{key}\" = \"{command}\"\n"));
        }
    }
    let bindings: helix_term::config::ConfigRaw = toml::from_str(&bindings)?;
    let mut test = Test::new(|config| {
        helix_term::keymap::merge_keys(&mut config.keys, bindings.keys.unwrap());
        // no terminal is needed for this
        config.editor.terminal_pane.shell = vec!["/does/not/exist".into()];
    })?;
    test.keys("<space>iifoo(bar) \"baz\"<ret>").await;
    test.wait_for("Bye").await;
    let text = transcript(&test.app).unwrap().text().to_string();
    for (key, command) in keys.iter().zip(&commands) {
        println!("{command}");
        for pane in ["k", "j"] {
            // it can hide the pane or go to another view
            let keys = format!("<C-w>{pane}%<F2>{key}<esc><esc><esc><C-w>i<esc>");
            assert!(test.keys(&keys).await, "{command} in {pane} quits");
            assert!(doc!(test.app.editor).is_agent_prompt(), "{command}");
            test.app.editor.macro_recording = None;
        }
        assert_eq!(*transcript(&test.app).unwrap().text(), *text, "{command}");
    }
    test.quit().await
}
