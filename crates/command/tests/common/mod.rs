use kiri_command::{Command, CommandManager, Greedy, Many, Suggestion, U32, Word};

pub type Manager = CommandManager<Source, String>;

pub struct Source {
    pub names: Vec<&'static str>,
}

pub fn source() -> Source {
    Source {
        names: vec!["beta", "Alpha", "alpine"],
    }
}

fn names(ctx: &kiri_command::Context<'_, Source, String>) -> Vec<Suggestion> {
    ctx.source
        .names
        .iter()
        .map(|name| Suggestion::described(*name, "a name"))
        .collect()
}

pub fn manager() -> Manager {
    CommandManager::new(vec![
        Command::literal("greet")
            .help("Greets someone")
            .example("greet Alpha")
            .executes(|_| Ok("hello".to_string()))
            .then(
                Command::arg("name", Word::new().suggests(names))
                    .help("Who to greet")
                    .executes(|ctx| Ok(format!("hi {}", ctx.get::<String>("name")))),
            ),
        Command::literal("add").help("Adds two numbers").then(
            Command::arg("left", U32).then(Command::arg("right", U32).executes(|ctx| {
                Ok((ctx.get::<u32>("left") + ctx.get::<u32>("right")).to_string())
            })),
        ),
        Command::literal("mode")
            .help("Picks a mode")
            .then(
                Command::literal("fast")
                    .help("Runs fast")
                    .executes(|_| Ok("fast".to_string())),
            )
            .then(
                Command::literal("slow")
                    .help("Runs slow")
                    .executes(|_| Ok("slow".to_string())),
            ),
        Command::literal("echo").help("Echoes words").then(
            Command::arg("words", Many::new(Word::new()))
                .executes(|ctx| Ok(ctx.get::<Vec<String>>("words").join("|"))),
        ),
        Command::literal("tag").help("Tags something").then(
            Command::arg(
                "kind",
                Word::new().suggests(|_| vec![Suggestion::new("b"), Suggestion::new("a")]),
            )
            .executes(|ctx| Ok(ctx.get::<String>("kind").clone()))
            .then(
                Command::literal("--force")
                    .executes(|ctx| Ok(format!("forced {}", ctx.get::<String>("kind")))),
            ),
        ),
        Command::literal("versions").then(
            Command::arg(
                "version",
                Word::new()
                    .suggests(|_| {
                        ["1.21", "1.9", "1.10"]
                            .into_iter()
                            .map(Suggestion::new)
                            .collect()
                    })
                    .preserve_order(),
            )
            .executes(|ctx| Ok(ctx.get::<String>("version").clone())),
        ),
        Command::literal("help")
            .help("Shows help")
            .then(Command::arg("command", Greedy).executes(|ctx| {
                let target = ctx.get::<String>("command");
                ctx.commands().help(ctx.source, target)
            })),
    ])
}
