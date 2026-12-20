#[derive(Debug, Default, PartialEq, Eq)]
pub struct GlobalFlags {
    pub verbose: u8,
    pub show_version: bool,
}

impl GlobalFlags {
    /// Takes `-v`, `-vv`, `--verbose`, `-V` and `--version` out of `args`, wherever they are.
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
                _ => true,
            })
            .collect();
        (flags, remaining)
    }
}
