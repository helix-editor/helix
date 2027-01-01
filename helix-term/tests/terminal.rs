//! Integration tests of the terminal pane. They run programs, whose output can take a moment, so
//! they wait for what they expect.

#![cfg(all(feature = "integration", unix))]

#[path = "test/helpers.rs"]
#[allow(dead_code)]
mod helpers;

use std::time::{Duration, Instant};

use helix_term::{application::Application, commands::MappableCommand};
use helix_view::{
    current_ref, doc, document::Mode, editor::TerminalPosition, graphics::Rect, input::parse_macro,
    tree::DockKind, Document,
};
use termina::event::{Event, KeyEvent};
use tokio::sync::mpsc::UnboundedSender;
use tokio_stream::wrappers::UnboundedReceiverStream;

use helpers::*;

const TIMEOUT: Duration = Duration::from_secs(20);
/// Opens the terminal and waits for the prompt.
const OPEN: &str = "<space>t";

struct Test {
    app: Application,
    keys: UnboundedSender<std::io::Result<Event>>,
    input: UnboundedReceiverStream<std::io::Result<Event>>,
}

fn config() -> helix_term::config::Config {
    let mut config = test_config();
    config.editor.terminal_pane.shell = ["env", "PS1=$ ", "ENV=", "sh"].map(String::from).into();
    // the tests wait for this after all keys
    config.editor.idle_timeout = Duration::from_millis(20);
    config
}

impl Test {
    fn new(config: helix_term::config::Config) -> anyhow::Result<Self> {
        let (keys, input) = tokio::sync::mpsc::unbounded_channel();
        Ok(Self {
            app: AppBuilder::new().with_config(config).build()?,
            keys,
            input: UnboundedReceiverStream::new(input),
        })
    }

    /// Opens the terminal and waits for the prompt.
    async fn open(config: helix_term::config::Config) -> anyhow::Result<Self> {
        let mut test = Self::new(config)?;
        test.keys(OPEN).await;
        assert!(test.is_focused());
        assert_eq!(test.app.editor.mode, Mode::Insert);
        test.keys("<esc>").await;
        test.wait_for_text("$ \n").await;
        Ok(test)
    }

    /// Returns whether the editor is still running.
    async fn keys(&mut self, keys: &str) -> bool {
        for key in parse_macro(keys).unwrap() {
            self.keys.send(Ok(Event::Key(KeyEvent::from(key)))).unwrap();
        }
        self.app.editor.reset_idle_timer();
        self.app.event_loop_until_idle(&mut self.input).await
    }

    async fn wait(&mut self, what: &str, is_done: impl Fn(&Application) -> bool) {
        let start = Instant::now();
        while !is_done(&self.app) {
            let text = terminal(&self.app).map(|doc| doc.text().to_string());
            assert!(start.elapsed() < TIMEOUT, "no {what}: {text:?}");
            tokio::time::sleep(Duration::from_millis(5)).await;
            // otherwise this waits for the next event, which may never come
            self.app.editor.reset_idle_timer();
            self.app.event_loop_until_idle(&mut self.input).await;
        }
    }

    /// Waits until the terminal shows exactly this at the end. It has to be in normal mode.
    async fn wait_for_text(&mut self, text: &str) {
        self.wait(text, |app| {
            terminal(app).is_some_and(|doc| doc.text().to_string().ends_with(text))
        })
        .await;
    }

    fn is_focused(&self) -> bool {
        doc!(self.app.editor).is_terminal()
    }

    fn register(&self, name: char) -> Vec<String> {
        let values = self.app.editor.registers.read(name, &self.app.editor);
        values.map_or_else(Vec::new, |values| values.map(Into::into).collect())
    }

    fn status(&self) -> String {
        let status = self.app.editor.get_status();
        status.map_or_else(String::new, |(text, _)| text.to_string())
    }

    /// The text of the line that the cursor is on, and its column.
    fn cursor(&self) -> (String, usize) {
        let (view, doc) = current_ref!(self.app.editor);
        let text = doc.text().slice(..);
        let cursor = doc.selection(view.id).primary().cursor(text);
        let line = text.char_to_line(cursor);
        let column = cursor - text.line_to_char(line);
        (text.line(line).to_string().trim_end().into(), column)
    }

    async fn quit(mut self) -> anyhow::Result<()> {
        assert!(!self.keys("<C-\\><esc><esc>:qa!<ret>").await);
        let errors = self.app.close().await;
        anyhow::ensure!(errors.is_empty(), "{errors:?}");
        Ok(())
    }
}

fn terminal(app: &Application) -> Option<&Document> {
    app.editor.documents().find(|doc| doc.is_terminal())
}

#[tokio::test(flavor = "multi_thread")]
async fn runs_programs() -> anyhow::Result<()> {
    let mut test = Test::open(config()).await?;
    test.keys("iecho $((40 + 2)) $TERM<ret><esc>").await;
    test.wait_for_text("\n42 xterm-256color\n$ \n").await;
    assert_eq!(test.cursor(), ("$".into(), 2));
    assert!(!terminal(&test.app).unwrap().is_modified());

    // movements, search and selections
    test.keys("k").await;
    assert_eq!(test.cursor(), ("42 xterm-256color".into(), 2));
    test.keys("ghw").await;
    assert_eq!(test.cursor().1, 2);
    test.keys("/256<ret>y").await;
    assert_eq!(test.register('"'), ["256"]);
    test.keys("xy").await;
    assert_eq!(test.register('"'), ["42 xterm-256color\n"]);

    // the size of the pane
    test.keys("istty size<ret><esc>").await;
    test.wait_for_text("\n14 120\n$ \n").await;
    test.quit().await
}

#[tokio::test(flavor = "multi_thread")]
async fn clipboard() -> anyhow::Result<()> {
    let mut test = Test::open(config()).await?;
    // from the terminal into a buffer
    test.keys("iecho from-terminal<ret><esc>").await;
    test.wait_for_text("\nfrom-terminal\n$ \n").await;
    test.keys("kx<space>y<C-w>k<space>p").await;
    assert!(!test.is_focused());
    let text = doc!(test.app.editor).text().to_string();
    assert!(text.contains("from-terminal"), "{text:?}");

    // from a buffer into the terminal, without running it
    test.keys("%diecho one two<esc>xy<C-w>jp").await;
    test.wait_for_text("\n$ echo one two\n").await;
    assert!(test.is_focused());
    assert_eq!(test.app.editor.mode, Mode::Normal);
    test.keys("i<ret><esc>").await;
    test.wait_for_text("\none two\n$ \n").await;
    test.keys("\"zP").await;
    test.wait_for_text("\none two\n$ \n").await;

    // programs can copy too
    test.keys("iprintf '\\033]52;c;aGk=\\007'<ret>").await;
    test.wait("copied text", |app| {
        let mut values = app.editor.registers.read('+', &app.editor).unwrap();
        values.next().as_deref() == Some("hi")
    })
    .await;
    test.quit().await
}

#[tokio::test(flavor = "multi_thread")]
async fn output_is_read_only() -> anyhow::Result<()> {
    let mut test = Test::open(config()).await?;
    test.keys("iecho abc<ret><esc>").await;
    test.wait_for_text("\nabc\n$ \n").await;
    let text = terminal(&test.app).unwrap().text().clone();
    for keys in [
        "%d",
        "%c",
        "xr-",
        "xJ",
        "x<gt>",
        "u",
        "U",
        "%|cat<ret>",
        ".",
    ] {
        test.keys(keys).await;
        assert_eq!(terminal(&test.app).unwrap().text(), &text, "{keys}");
        assert_eq!(test.app.editor.mode, Mode::Normal, "{keys}");
        assert!(!test.status().is_empty(), "{keys}");
    }
    for command in [":w", ":w /tmp/file", ":reload"] {
        test.keys(&format!("{command}<ret>")).await;
        assert!(test.status().contains("file"), "{command}");
        assert!(test.is_focused(), "{command}");
    }
    test.quit().await
}

/// No command may change the output or bring the editor into a bad state.
#[tokio::test(flavor = "multi_thread")]
async fn all_commands() -> anyhow::Result<()> {
    let commands: Vec<_> = MappableCommand::STATIC_COMMAND_LIST
        .iter()
        .map(|command| command.name())
        // stops the process
        .filter(|name| *name != "suspend")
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
    let config: helix_term::config::ConfigRaw = toml::from_str(&bindings)?;
    let mut test_config = self::config();
    helix_term::keymap::merge_keys(&mut test_config.keys, config.keys.unwrap());

    let mut test = Test::open(test_config).await?;
    // some commands paste, which must not run anything
    test.keys(
        "iecho 'foo(bar) \"baz\"'; echo ./Cargo.toml; stty -echo; cat <gt>/dev/null<ret><esc>",
    )
    .await;
    test.wait_for_text("\n./Cargo.toml\n\n").await;
    let text = terminal(&test.app).unwrap().text().to_string();
    for (key, command) in keys.iter().zip(&commands) {
        println!("{command}");
        for select in ["%", "ggvj"] {
            // it can hide the pane or go to another view
            let keys = format!("{select}<F2>{key}<esc><esc><esc><C-w>T<C-\\>");
            assert!(test.keys(&keys).await, "{command} with {select} quits");
            assert!(test.is_focused(), "{command} with {select}");
            test.app.editor.macro_recording = None;
        }
        assert_eq!(*terminal(&test.app).unwrap().text(), *text, "{command}");
    }
    test.quit().await
}

#[tokio::test(flavor = "multi_thread")]
async fn follows_the_output() -> anyhow::Result<()> {
    let mut config = config();
    config.editor.terminal_pane.scrollback = 20;
    let mut test = Test::open(config).await?;
    let on_screen = |test: &Test| {
        let (view, doc) = current_ref!(test.app.editor);
        let anchor = doc.view_offset(view.id).anchor;
        doc.text().line(doc.text().char_to_line(anchor)).to_string()
    };
    // each line of input prints one
    test.keys("istty -echo; while read x; do echo line $x; done<ret>")
        .await;
    test.keys("1<ret>2<ret>3<ret>4<ret>5<ret>6<ret>7<ret>8<ret><esc>")
        .await;
    test.wait_for_text("line 7\nline 8\n\n").await;
    let top = on_screen(&test);

    // The cursor goes along on the last line, also while another view has the focus. Pasting lets
    // the program go on without leaving normal mode. Only the last line isn't sent yet.
    let registers = &mut test.app.editor.registers;
    registers.write('a', vec!["9\n10\n11\n12\n13\n14\n15\n16\n ".into()])?;
    registers.write('b', vec!["x\ny\nz\n ".into()])?;
    test.keys("\"ap<C-w>k").await;
    test.wait_for_text("line 15\nline 16\n\n").await;
    test.keys("<C-w>j").await;
    assert_eq!(test.cursor(), (String::new(), 0));
    test.keys("k").await;
    assert_eq!(test.cursor().0, "line 16");
    assert_ne!(on_screen(&test), top);

    // elsewhere the text stays where it is
    test.keys("?line 9<ret>").await;
    let top = on_screen(&test);
    test.keys("\"bp").await;
    test.wait_for_text("line y\nline z\n\n").await;
    assert_eq!(test.cursor(), ("line 9".into(), 5));
    assert_eq!(on_screen(&test), top);

    // until it's dropped from the scrollback
    for _ in 0..20 {
        test.keys("\"bp").await;
    }
    test.wait("new output", |app| {
        !terminal(app)
            .unwrap()
            .text()
            .to_string()
            .contains("line 16")
    })
    .await;
    test.keys("").await;
    assert_ne!(test.cursor().0, "line 9");
    assert!(terminal(&test.app).unwrap().text().len_lines() < 40);
    test.quit().await
}

#[tokio::test(flavor = "multi_thread")]
async fn closing() -> anyhow::Result<()> {
    let mut test = Test::open(config()).await?;
    // what runs in it goes on while it's hidden
    test.keys("ix=kept<ret><esc>").await;
    for hide in ["<space>t", "<C-w>q", ":q<ret>", ":wq<ret>"] {
        assert!(test.keys(hide).await);
        assert!(terminal(&test.app).is_none(), "{hide}");
        assert!(!test.is_focused());
        assert_eq!(test.app.editor.tree.area(), Rect::new(0, 0, 120, 149));
        test.keys(&format!("{OPEN}echo $x<ret><esc>")).await;
        test.wait_for_text("\nkept\n$ \n").await;
    }
    for end in [":q!<ret>", ":bc<ret>", ":bc!<ret>", "iexit<ret>", "i<C-d>"] {
        assert!(test.keys(end).await);
        test.wait(end, |app| terminal(app).is_none()).await;
        assert!(!test.is_focused());
        assert_eq!(test.app.editor.mode, Mode::Normal);
        test.keys(&format!("{OPEN}echo \"<lt>$x<gt>\"<ret><esc>"))
            .await;
        test.wait_for_text("\n<>\n$ \n").await;
    }
    test.keys("iexit 3<ret>").await;
    test.wait("end", |app| terminal(app).is_none()).await;
    assert!(test.status().contains('3'), "{}", test.status());

    // it doesn't keep the editor open
    test.keys(OPEN).await;
    test.keys("<esc><C-w>k").await;
    assert!(!test.keys(":q<ret>").await);
    test.app.close().await;

    let mut config = config();
    config.editor.terminal_pane.shell = vec!["/does/not/exist".into()];
    let mut test = Test::new(config)?;
    test.keys(OPEN).await;
    assert!(test.status().contains("Unable to start"));
    assert!(terminal(&test.app).is_none());
    test.quit().await
}

#[tokio::test(flavor = "multi_thread")]
async fn position() -> anyhow::Result<()> {
    use TerminalPosition::*;
    // the screen has 120 columns and 150 lines, one of them for messages
    for (position, pane, split) in [
        (Bottom, (0, 129, 120, 20), (0, 0, 120, 129)),
        (Top, (0, 0, 120, 20), (0, 20, 120, 129)),
        (Left, (0, 0, 39, 149), (40, 0, 80, 149)),
        (Right, (81, 0, 39, 149), (0, 0, 80, 149)),
    ] {
        let mut config = config();
        config.editor.terminal_pane.position = position;
        config.editor.terminal_pane.height = 20;
        config.editor.terminal_pane.width = 40;
        let mut test = Test::open(config).await?;
        let rect = |(x, y, width, height)| Rect::new(x, y, width, height);
        let tree = &test.app.editor.tree;
        let view = tree.docked(DockKind::Terminal).unwrap();
        assert_eq!(tree.get(view).area, rect(pane), "{position:?}");
        let view = tree.focused_split().unwrap();
        assert_eq!(tree.get(view).area, rect(split), "{position:?}");
        // changed while it runs
        test.keys(":set terminal-pane.position left<ret>").await;
        test.keys(":set terminal-pane.width 50<ret>").await;
        test.keys("i<C-u>stty size<ret><esc>").await;
        test.wait_for_text("\n148 49\n$ \n").await;
        test.quit().await?;
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn escape() -> anyhow::Result<()> {
    // full screen programs get it
    let mut test = Test::open(config()).await?;
    test.keys("iprintf '\\033[?1049h\\033[H'; cat -v<ret>")
        .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    test.keys("<esc>x<ret>").await;
    assert_eq!(test.app.editor.mode, Mode::Insert);
    test.keys("<C-\\>").await;
    assert_eq!(test.app.editor.mode, Mode::Normal);
    test.wait_for_text("^[x\n\n").await;
    test.quit().await?;

    let mut config = config();
    config.editor.terminal_pane.escape_to_normal_mode = false;
    let mut test = Test::new(config)?;
    test.keys(OPEN).await;
    test.keys("<esc>").await;
    assert_eq!(test.app.editor.mode, Mode::Insert);
    test.quit().await
}
