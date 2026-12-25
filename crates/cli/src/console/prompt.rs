use std::{
    future,
    io::{self, Write},
    iter,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::{
    console::commands::ConsoleCommands,
    console::commands::InstanceFiles,
    console::view::{ConsoleView, Request},
    shell::history::History,
    shell::terminal::{self, Input, RawGuard},
    theme::Theme,
};

const INPUT_PATIENCE: Duration = Duration::from_millis(50);
const MAX_BATCH: usize = 256;

enum Message {
    Text(String),
    Answer(String),
    Input(Input),
    Close,
}

/// Owns the terminal until it is dropped: everything shown meanwhile has to go through it.
pub struct ConsolePrompt {
    messages: Sender<Message>,
    interrupts: UnboundedReceiver<()>,
    is_closing: Arc<AtomicBool>,
    input: Option<JoinHandle<()>>,
    screen: Option<JoinHandle<()>>,
    _raw: RawGuard,
}

pub struct PromptWriter {
    messages: Sender<Message>,
    message: fn(String) -> Message,
}

struct Requests {
    commands: UnboundedSender<Vec<u8>>,
    interrupts: UnboundedSender<()>,
}

impl ConsolePrompt {
    pub fn open(
        name: &str,
        files: InstanceFiles,
        theme: Theme,
    ) -> io::Result<(Self, UnboundedReceiver<Vec<u8>>)> {
        let raw = RawGuard::enter()?;
        let (messages, received) = channel();
        let (commands, sent_commands) = unbounded_channel();
        let (interrupt, interrupts) = unbounded_channel();
        let is_closing = Arc::new(AtomicBool::new(false));
        let requests = Requests {
            commands,
            interrupts: interrupt,
        };
        let prompt = format!("{name}> ");
        let screen = thread::spawn(move || {
            let _ = show(&prompt, files, &theme, &received, &requests);
        });
        let input = thread::spawn({
            let messages = messages.clone();
            let is_closing = Arc::clone(&is_closing);
            move || {
                let _ = forward_input(&messages, &is_closing);
            }
        });
        let opened = Self {
            messages,
            interrupts,
            is_closing,
            input: Some(input),
            screen: Some(screen),
            _raw: raw,
        };
        Ok((opened, sent_commands))
    }

    pub fn print(&self, text: impl Into<String>) {
        let _ = self.messages.send(Message::Text(text.into()));
    }

    pub fn text_writer(&self) -> PromptWriter {
        self.writer(Message::Text)
    }

    pub fn answer_writer(&self) -> PromptWriter {
        self.writer(Message::Answer)
    }

    pub async fn interrupted(&mut self) {
        if self.interrupts.recv().await.is_none() {
            future::pending::<()>().await;
        }
    }

    fn writer(&self, message: fn(String) -> Message) -> PromptWriter {
        PromptWriter {
            messages: self.messages.clone(),
            message,
        }
    }
}

impl Drop for ConsolePrompt {
    fn drop(&mut self) {
        self.is_closing.store(true, Ordering::Release);
        let _ = self.input.take().map(JoinHandle::join);
        let _ = self.messages.send(Message::Close);
        let _ = self.screen.take().map(JoinHandle::join);
    }
}

/// Every write has to be made of whole lines.
impl Write for PromptWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let text = String::from_utf8_lossy(bytes).into_owned();
        self.messages
            .send((self.message)(text))
            .map_err(|_| io::ErrorKind::BrokenPipe)?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Requests {
    fn pass_on(&self, request: Request) {
        match request {
            Request::Send(line) => {
                let _ = self.commands.send(line.into_bytes());
            }
            Request::Stop => {
                let _ = self.interrupts.send(());
            }
        }
    }
}

fn show(
    prompt: &str,
    files: InstanceFiles,
    theme: &Theme,
    messages: &Receiver<Message>,
    requests: &Requests,
) -> io::Result<()> {
    let commands = ConsoleCommands::new(files);
    let mut history = History::default();
    let mut view = ConsoleView::new(&commands, prompt, &mut history, theme, terminal::size());
    let mut stdout = io::stdout();
    loop {
        stdout.write_all(view.paint().as_bytes())?;
        stdout.flush()?;
        let Ok(first) = messages.recv() else {
            return Ok(());
        };

        view.resize(terminal::size());
        for message in iter::once(first).chain(messages.try_iter().take(MAX_BATCH)) {
            match message {
                Message::Text(text) => view.print(&text),
                Message::Answer(line) => view.answer(&line),
                Message::Input(input) => {
                    if let Some(request) = view.handle(input) {
                        requests.pass_on(request);
                    }
                }
                Message::Close => {
                    stdout.write_all(view.close().as_bytes())?;
                    return stdout.flush();
                }
            }
        }
    }
}

fn forward_input(messages: &Sender<Message>, is_closing: &AtomicBool) -> io::Result<()> {
    while !is_closing.load(Ordering::Acquire) {
        if let Some(input) = terminal::poll_input(INPUT_PATIENCE)?
            && messages.send(Message::Input(input)).is_err()
        {
            break;
        }
    }

    Ok(())
}
