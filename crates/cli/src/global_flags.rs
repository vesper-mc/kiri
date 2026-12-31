#[derive(Debug, Default, PartialEq, Eq)]
pub struct GlobalFlags {
    pub verbose: u8,
    pub show_version: bool,
    pub json: bool,
}

impl GlobalFlags {
    pub fn extract(args: impl IntoIterator<Item = String>) -> (Self, Vec<String>) {
        let mut flags = Self::default();
        let remaining = args
            .into_iter()
            .filter(|arg| match arg.as_str() {
                "-v" | "--verbose" => {
                    flags.verbose = flags.verbose.saturating_add(1);
                    false
                }
                "-vv" => {
                    flags.verbose = flags.verbose.saturating_add(2);
                    false
                }
                "-V" | "--version" => {
                    flags.show_version = true;
                    false
                }
                "--json" => {
                    flags.json = true;
                    false
                }
                _ => true,
            })
            .collect();
        (flags, remaining)
    }
}
