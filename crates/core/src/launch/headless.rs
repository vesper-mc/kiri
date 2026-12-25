use std::{fs, path::Path};

use kiri_meta::{maven::MavenCoordinate, version::Version};

use crate::error::{Error, Result};

const AGENT: &[u8] = include_bytes!("../../../../java/headless.jar");

pub(crate) const ENV: [(&str, &str); 2] = [
    ("SDL_VIDEO_DRIVER", "offscreen"),
    ("ALSOFT_DRIVERS", "null"),
];

const LIGHT_JVM_ARGUMENTS: [&str; 2] = ["-XX:TieredStopAtLevel=1", "-XX:+UseCompactObjectHeaders"];
const LIGHT_GARBAGE_COLLECTOR: &str = "-XX:+UseSerialGC";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadlessMode {
    WithoutRendering,
    FullRate,
    Offscreen,
}

impl HeadlessMode {
    pub(crate) fn agent_argument(self, agent: &Path) -> String {
        let option = match self {
            Self::WithoutRendering => "without-rendering",
            Self::FullRate => "full-rate",
            Self::Offscreen => "offscreen",
        };
        format!("-javaagent:{}={option}", agent.display())
    }

    pub(crate) fn light_jvm_arguments<'a>(
        self,
        mut chosen: impl Iterator<Item = &'a String>,
    ) -> impl Iterator<Item = &'static str> {
        let is_light = self != Self::Offscreen;
        let collector = is_light && !chosen.any(|argument| selects_garbage_collector(argument));
        LIGHT_JVM_ARGUMENTS
            .into_iter()
            .filter(move |_| is_light)
            .chain(collector.then_some(LIGHT_GARBAGE_COLLECTOR))
    }
}

fn selects_garbage_collector(argument: &str) -> bool {
    argument.starts_with("-XX:+Use") && argument.ends_with("GC")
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
