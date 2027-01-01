//! A program that runs in a terminal emulator.

use std::{
    collections::HashMap,
    io,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, OnceLock,
    },
};

use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    event_loop::{EventLoop, EventLoopSender, Msg},
    grid::{Dimensions, Scroll},
    sync::FairMutex,
    term::{Config, Term, TermMode},
    tty,
};

/// Gets the events of the terminal, mostly in the thread that reads the output.
#[derive(Clone)]
pub struct Listener {
    events: mpsc::Sender<Event>,
    /// Set as soon as the program can be written to.
    input: Arc<OnceLock<EventLoopSender>>,
    is_dirty: Arc<AtomicBool>,
    request_redraw: Arc<dyn Fn() + Send + Sync>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            Event::Wakeup => {
                // Nothing new has to be requested until this was drawn.
                if !self.is_dirty.swap(true, Ordering::AcqRel) {
                    (self.request_redraw)();
                }
            }
            // Programs wait for these replies.
            Event::PtyWrite(text) => {
                if let Some(input) = self.input.get() {
                    let _ = input.send(Msg::Input(text.into_bytes().into()));
                }
            }
            Event::Title(_)
            | Event::ResetTitle
            | Event::ClipboardStore(..)
            | Event::ColorRequest(..)
            | Event::ChildExit(_)
            | Event::Exit => {
                let _ = self.events.send(event);
                (self.request_redraw)();
            }
            _ => (),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size {
    pub columns: u16,
    pub rows: u16,
}

impl Size {
    /// The emulator needs at least one line, and two columns for wide characters.
    pub fn new(columns: u16, rows: u16) -> Self {
        Self {
            columns: columns.max(2),
            rows: rows.max(1),
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows.into()
    }

    fn screen_lines(&self) -> usize {
        self.rows.into()
    }

    fn columns(&self) -> usize {
        self.columns.into()
    }
}

impl From<Size> for WindowSize {
    fn from(size: Size) -> Self {
        Self {
            num_lines: size.rows,
            num_cols: size.columns,
            // unknown
            cell_width: 0,
            cell_height: 0,
        }
    }
}

pub struct Process {
    term: Arc<FairMutex<Term<Listener>>>,
    input: EventLoopSender,
    events: mpsc::Receiver<Event>,
    is_dirty: Arc<AtomicBool>,
    size: Size,
}

impl Process {
    /// Starts `command`, or the user's shell if it's empty.
    pub fn spawn(
        command: &[String],
        directory: PathBuf,
        size: Size,
        scrollback: usize,
    ) -> io::Result<Self> {
        let shell = command
            .split_first()
            .map(|(program, args)| tty::Shell::new(program.clone(), args.to_vec()));
        let env = [
            ("TERM", "xterm-256color"),
            ("COLORTERM", "truecolor"),
            // otherwise programs think that they can use the features of the outer terminal
            ("TERM_PROGRAM", "helix"),
            ("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION")),
        ];
        let options = tty::Options {
            shell,
            working_directory: Some(directory),
            drain_on_exit: true,
            env: HashMap::from(env.map(|(name, value)| (name.into(), value.into()))),
            #[cfg(windows)]
            escape_args: true,
        };
        let pty = tty::new(&options, size.into(), 0)?;

        let (sender, events) = mpsc::channel();
        let listener = Listener {
            events: sender,
            input: Arc::default(),
            is_dirty: Arc::default(),
            request_redraw: Arc::new(helix_event::redraw_requester()),
        };
        let config = Config {
            scrolling_history: scrollback,
            ..Default::default()
        };
        let term = Arc::new(FairMutex::new(Term::new(config, &size, listener.clone())));
        let event_loop = EventLoop::new(term.clone(), listener.clone(), pty, true, false)?;
        let input = event_loop.channel();
        let _ = listener.input.set(input.clone());
        event_loop.spawn();
        Ok(Self {
            term,
            input,
            events,
            is_dirty: listener.is_dirty,
            size,
        })
    }

    pub fn with_term<T>(&self, f: impl FnOnce(&Term<Listener>) -> T) -> T {
        f(&self.term.lock())
    }

    pub fn mode(&self) -> TermMode {
        self.with_term(|term| *term.mode())
    }

    /// Sends bytes to the program and shows the end of the output.
    pub fn input(&self, bytes: Vec<u8>) {
        // an empty write would be taken for the end of the input
        if bytes.is_empty() {
            return;
        }
        self.scroll(Scroll::Bottom);
        self.send(bytes);
    }

    /// Sends bytes to the program.
    pub fn send(&self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            let _ = self.input.send(Msg::Input(bytes.into()));
        }
    }

    pub fn scroll(&self, scroll: Scroll) {
        self.term.lock().scroll_display(scroll);
    }

    /// Returns whether the size changed.
    pub fn resize(&mut self, size: Size) -> bool {
        if self.size == size {
            return false;
        }
        self.size = size;
        self.term.lock().resize(size);
        let _ = self.input.send(Msg::Resize(size.into()));
        true
    }

    pub fn next_event(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    /// Whether there was output since the last call.
    pub fn take_dirty(&self) -> bool {
        self.is_dirty.swap(false, Ordering::AcqRel)
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // The program gets a hangup when the thread that reads its output ends.
        let _ = self.input.send(Msg::Shutdown);
    }
}
