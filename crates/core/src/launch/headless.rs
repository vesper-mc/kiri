use std::{fs, path::Path};

use kiri_meta::{maven::MavenCoordinate, version::Version};

use crate::error::{Error, Result};

const AGENT: &[u8] = include_bytes!("../../../../java/headless.jar");

pub(crate) const ENV: [(&str, &str); 2] = [
    ("SDL_VIDEO_DRIVER", "offscreen"),
    ("ALSOFT_DRIVERS", "null"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadlessMode {
    WithoutRendering,
    Offscreen,
}

impl HeadlessMode {
    pub(crate) fn agent_argument(self, agent: &Path) -> String {
        let option = match self {
            Self::WithoutRendering => "without-rendering",
            Self::Offscreen => "offscreen",
        };
        format!("-javaagent:{}={option}", agent.display())
    }
}

pub fn ensure_supported(version: &Version) -> Result<()> {
    let uses_sdl = version.libraries.iter().any(|library| {
        MavenCoordinate::parse(&library.name)
            .is_ok_and(|name| name.group == "org.lwjgl" && name.artifact == "lwjgl-sdl")
    });
    if uses_sdl {
        Ok(())
    } else {
        Err(Error::HeadlessUnsupported {
            version: version.id.clone(),
        })
    }
}

pub fn install_agent(file: &Path) -> Result<()> {
    if fs::read(file).is_ok_and(|installed| installed == AGENT) {
        return Ok(());
    }

    kiri_fs::write(file, AGENT).map_err(|source| Error::io(file, source))
}
