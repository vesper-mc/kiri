use std::path::{Path, PathBuf};

use crate::{dedicated_server::properties::Properties, error::Result};

pub const URL: &str = "https://aka.ms/MinecraftEULA";

const KEY: &str = "eula";

pub fn file(game_directory: &Path) -> PathBuf {
    game_directory.join("eula.txt")
}

pub fn is_accepted(game_directory: &Path) -> Result<bool> {
    Ok(Properties::load(&file(game_directory))?
        .iter()
        .any(|(key, value)| key == KEY && value.eq_ignore_ascii_case("true")))
}

pub fn accept(game_directory: &Path) -> Result<()> {
    let file = file(game_directory);
    let mut properties = Properties::load(&file)?;
    properties.set(KEY, "true")?;
    properties.save(&file)
}
