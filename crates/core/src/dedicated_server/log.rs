const LISTENING: &str = "Starting Minecraft server on ";
const DONE: &str = "Done (";
const HELP_HINT: &str = "! For help, type \"help\"";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ready {
    pub port: Option<u16>,
}

#[derive(Debug, Default)]
pub struct ReadyWatcher {
    port: Option<u16>,
    is_ready: bool,
}

impl ReadyWatcher {
    /// Players can write the same text in the chat, so only the first match counts.
    pub fn observe(&mut self, line: &str) -> Option<Ready> {
        if self.is_ready {
            return None;
        }

        if let Some((_, address)) = line.split_once(LISTENING) {
            self.port = address
                .trim_end()
                .rsplit_once(':')
                .and_then(|(_, port)| port.parse().ok());
        }

        self.is_ready = line.contains(DONE) && line.contains(HELP_HINT);
        self.is_ready.then_some(Ready { port: self.port })
    }
}
