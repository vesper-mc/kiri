use std::path::{Path, PathBuf};

use kiri_command::{
    Command, CommandManager, Completion, Greedy, HelpPage, Suggestion, U32, Word, help_target,
};
use kiri_core::{options::Options, server};

use crate::{command::CommandInput, shell::completer::Completer};

const SEPARATOR: char = ';';
const WITH_FREE_TEXT: [&str; 3] = ["chat", "command", "type"];
const OPTION_PREFIX: &str = "key_";
const KEY_PREFIX: &str = "key.";
const UNBOUND: &str = "key.keyboard.unknown";
const EVENTS: [(&str, &str); 6] = [
    ("title", "The title screen is reached"),
    ("joined", "A world is joined"),
    ("screen", "A screen opens or closes"),
    ("died", "The player dies"),
    ("disconnected", "The player leaves a world or server"),
    ("chat", "A chat message arrives"),
];

type Node = Command<GameFiles, ConsoleAction>;
type Words = Word<GameFiles, ConsoleAction>;

pub struct GameFiles {
    options: PathBuf,
    servers: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConsoleAction {
    Send,
    Help(Box<HelpPage>),
    Clear,
}

pub struct ConsoleCommands {
    commands: CommandManager<GameFiles, ConsoleAction>,
    files: GameFiles,
}

impl GameFiles {
    pub fn new(game_directory: &Path) -> Self {
        Self {
            options: game_directory.join("options.txt"),
            servers: game_directory.join("servers.dat"),
        }
    }

    fn keys(&self) -> Vec<Suggestion> {
        let options = Options::load(&self.options).unwrap_or_default();
        options
            .iter()
            .filter(|(_, bound_to)| *bound_to != UNBOUND)
            .filter_map(|(option, _)| option.strip_prefix(OPTION_PREFIX))
            .map(|key| Suggestion::new(key.strip_prefix(KEY_PREFIX).unwrap_or(key)))
            .collect()
    }

    fn addresses(&self) -> Vec<Suggestion> {
        server::list(&self.servers)
            .unwrap_or_default()
            .into_iter()
            .map(|server| Suggestion::described(server.address, server.name))
            .collect()
    }
}

impl ConsoleCommands {
    pub fn new(files: GameFiles) -> Self {
        Self {
            commands: build(),
            files,
        }
    }

    /// Only `help` and `clear` are checked here: the game checks the commands it gets.
    pub fn parse(&self, line: &str) -> Result<ConsoleAction, String> {
        let last = &line[last_command_start(line)..];
        if let Some(target) = help_target(last).filter(|_| !has_free_text(last)) {
            return match target {
                "" => Ok(help(self.commands.overview_page())),
                target => self.commands.help_page(&self.files, target).map(help),
            };
        }

        match name_of(line) {
            "help" | "?" | "clear" | "cls" => self.commands.execute(&self.files, line),
            _ => Ok(ConsoleAction::Send),
        }
    }
}

impl Completer for ConsoleCommands {
    fn suggest(&self, text: &str, cursor: usize) -> Completion {
        let start = last_command_start(&text[..cursor]);
        let completion = self
            .commands
            .suggest(&self.files, &text[start..], cursor - start);
        Completion {
            start: start + completion.start,
            ..completion
        }
    }

    fn matched(&self, text: &str) -> usize {
        let start = last_command_start(text);
        start + self.commands.matched(&self.files, &text[start..])
    }
}

fn last_command_start(line: &str) -> usize {
    let mut start = 0;
    while !has_free_text(&line[start..]) {
        let Some(separator) = line[start..].find(SEPARATOR) else {
            break;
        };

        start += separator + SEPARATOR.len_utf8();
    }

    start
}

fn has_free_text(command: &str) -> bool {
    WITH_FREE_TEXT.contains(&name_of(command))
}

fn name_of(command: &str) -> &str {
    command.split_whitespace().next().unwrap_or("")
}

fn build() -> CommandManager<GameFiles, ConsoleAction> {
    CommandManager::new(vec![
        Command::literal("connect").help("Join a server").then(
            sent(Command::arg(
                "address",
                Words::new().suggests(|ctx| ctx.source.addresses()),
            ))
            .help("Host name, optionally with :port"),
        ),
        sent(Command::literal("disconnect")).help("Leave the server or world"),
        Command::literal("chat")
            .help("Send a chat message")
            .then(sent(Command::arg("message", Greedy)).help("The rest of the line, ; included")),
        Command::literal("command")
            .help("Run a command of the server or world")
            .example("command time set day")
            .then(
                sent(Command::arg("text", Greedy))
                    .help("The rest of the line without /, ; included"),
            ),
        sent(Command::literal("respawn")).help("Leave the death screen"),
        sent(Command::literal("close")).help("Close a screen that Esc would close"),
        Command::literal("press")
            .help("Hold a key until it is released")
            .then(sent(key())),
        Command::literal("release")
            .help("Let go of a pressed key")
            .then(sent(key())),
        Command::literal("tap")
            .help("Press a key for a number of ticks")
            .example("tap forward 20; tap jump")
            .then(sent(key()).then(ticks().help("20 are one second (1 by default)"))),
        Command::literal("type")
            .help("Type text into the selected text field")
            .example("tap chat; wait screen; type hello")
            .then(sent(Command::arg("text", Greedy)).help("The rest of the line, ; included")),
        view("turn", "Turn the view by an angle"),
        view("look", "Turn the view to an angle"),
        sent(Command::literal("state")).help("Show the position, view, health and open screen"),
        wait(),
        sent(Command::literal("quit")).help("Save and exit the game"),
        Command::literal("help")
            .alias("?")
            .help("Show the help of a command")
            .executes(|ctx| Ok(help(ctx.commands().overview_page())))
            .then(
                Command::arg("command", CommandInput)
                    .help("Command to explain")
                    .executes(|ctx| {
                        ctx.commands()
                            .help_page(ctx.source, ctx.get::<String>("command"))
                            .map(help)
                    }),
            ),
        Command::literal("clear")
            .alias("cls")
            .help("Clear the screen")
            .executes(|_| Ok(ConsoleAction::Clear)),
    ])
}

fn help(page: HelpPage) -> ConsoleAction {
    ConsoleAction::Help(Box::new(page))
}

fn sent(node: Node) -> Node {
    node.executes(|_| Ok(ConsoleAction::Send))
}

fn key() -> Node {
    Command::arg("key", Words::new().suggests(|ctx| ctx.source.keys()))
        .help("A key mapping (attack, hotbar.1) or a key itself (keyboard.enter, mouse.left)")
}

fn ticks() -> Node {
    sent(Command::arg("ticks", U32))
}

fn view(name: &str, help: &str) -> Node {
    Command::literal(name).help(help).then(
        Command::arg("yaw", Words::new())
            .help("Degrees to the right")
            .then(sent(Command::arg("pitch", Words::new())).help("Degrees down")),
    )
}

fn wait() -> Node {
    let wait = Command::literal("wait")
        .help("Delay the commands after it")
        .example("connect localhost; wait joined 600; state")
        .then(ticks().help("20 are one second"));
    EVENTS.into_iter().fold(wait, |wait, (event, help)| {
        wait.then(
            sent(Command::literal(event))
                .help(help)
                .then(ticks().help("Give up after this many (20 are one second)")),
        )
    })
}
