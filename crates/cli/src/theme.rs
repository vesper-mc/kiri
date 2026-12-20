pub mod ansi;
pub mod paint;
pub mod palettes;

use std::{
    fmt, fs,
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

use kiri_core::paths::Paths;
use kiri_fs as file;
use serde::{Deserialize, Serialize};

use self::ansi::{RESET, REVERSED};

#[derive(Debug, PartialEq, Eq)]
pub enum ThemeError {
    NotFound(String),
    Invalid(String),
}

impl fmt::Display for ThemeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(name) => write!(f, "theme not found: {name}"),
            Self::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for ThemeError {}

pub const DEFAULT_THEME_NAME: &str = "default";
pub const EXAMPLE_FILE_NAME: &str = "_example.json";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Default,
    Ansi(u8),
    Rgb(u8, u8, u8),
}

impl Color {
    pub fn parse_hex(input: &str) -> Result<Self, String> {
        let hex = input.trim().strip_prefix('#').unwrap_or(input.trim());
        if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!("invalid hex color: {input}"));
        }

        let red = u8::from_str_radix(&hex[0..2], 16).map_err(|error| error.to_string())?;
        let green = u8::from_str_radix(&hex[2..4], 16).map_err(|error| error.to_string())?;
        let blue = u8::from_str_radix(&hex[4..6], 16).map_err(|error| error.to_string())?;
        Ok(Self::Rgb(red, green, blue))
    }

    pub fn to_hex(self) -> Option<String> {
        match self {
            Self::Rgb(red, green, blue) => Some(format!("#{red:02x}{green:02x}{blue:02x}")),
            Self::Default | Self::Ansi(_) => None,
        }
    }

    pub fn fg(self) -> String {
        match self {
            Self::Default => String::new(),
            Self::Ansi(code) => format!("\x1b[{code}m"),
            Self::Rgb(red, green, blue) => format!("\x1b[38;2;{red};{green};{blue}m"),
        }
    }

    pub fn bg(self) -> String {
        match self {
            Self::Default | Self::Ansi(_) => String::new(),
            Self::Rgb(red, green, blue) => format!("\x1b[48;2;{red};{green};{blue}m"),
        }
    }

    pub fn italic_fg(self) -> String {
        match self {
            Self::Default => String::from("\x1b[3m"),
            Self::Ansi(code) => format!("\x1b[3;{code}m"),
            Self::Rgb(red, green, blue) => format!("\x1b[3;38;2;{red};{green};{blue}m"),
        }
    }

    pub fn wrap(self, text: &str) -> String {
        if text.is_empty() || self == Self::Default {
            return text.to_owned();
        }

        format!("{}{text}{RESET}", self.fg())
    }

    pub fn paint(self, text: &str, colored: bool) -> String {
        if colored {
            self.wrap(text)
        } else {
            text.to_owned()
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Style<'a> {
    theme: &'a Theme,
    colored: bool,
}

impl<'a> Style<'a> {
    pub fn new(theme: &'a Theme, colored: bool) -> Self {
        Self { theme, colored }
    }

    pub fn stdout(theme: &'a Theme) -> Self {
        Self::new(theme, io::stdout().is_terminal())
    }

    pub fn stderr(theme: &'a Theme) -> Self {
        Self::new(theme, io::stderr().is_terminal())
    }

    pub fn is_colored(&self) -> bool {
        self.colored
    }

    pub fn prompt(&self, text: &str) -> String {
        self.theme.prompt.paint(text, self.colored)
    }

    pub fn accent(&self, text: &str) -> String {
        self.theme.accent.paint(text, self.colored)
    }

    pub fn text(&self, text: &str) -> String {
        self.theme.text.paint(text, self.colored)
    }

    pub fn muted(&self, text: &str) -> String {
        self.theme.muted.paint(text, self.colored)
    }

    pub fn service(&self, text: &str) -> String {
        self.theme.service.paint(text, self.colored)
    }

    pub fn info(&self, text: &str) -> String {
        self.theme.info.paint(text, self.colored)
    }

    pub fn warning(&self, text: &str) -> String {
        self.theme.warning.paint(text, self.colored)
    }

    pub fn error(&self, text: &str) -> String {
        self.theme.error.paint(text, self.colored)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub name: String,
    pub prompt: Color,
    pub accent: Color,
    pub text: Color,
    pub muted: Color,
    pub selection_fg: Color,
    pub selection_bg: Color,
    pub service: Color,
    pub info: Color,
    pub warning: Color,
    pub error: Color,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            name: DEFAULT_THEME_NAME.to_owned(),
            prompt: Color::Default,
            accent: Color::Default,
            text: Color::Default,
            muted: Color::Ansi(2),
            selection_fg: Color::Default,
            selection_bg: Color::Default,
            service: Color::Default,
            info: Color::Default,
            warning: Color::Ansi(33),
            error: Color::Ansi(31),
        }
    }
}

impl Theme {
    pub fn style(&self, colored: bool) -> Style<'_> {
        Style::new(self, colored)
    }

    pub fn selection_style(&self) -> String {
        if self.selection_bg == Color::Default {
            REVERSED.to_owned()
        } else {
            format!("{}{}", self.selection_fg.fg(), self.selection_bg.bg())
        }
    }

    pub fn from_json(name: &str, bytes: &[u8]) -> Result<Self, String> {
        let parsed: ThemeFile = serde_json::from_slice(bytes)
            .map_err(|error| format!("invalid theme JSON: {error}"))?;
        let mut theme = Self {
            name: name.to_owned(),
            ..Self::default()
        };
        apply_hex(&mut theme.prompt, "prompt", parsed.prompt.as_deref())?;
        apply_hex(&mut theme.accent, "accent", parsed.accent.as_deref())?;
        apply_hex(&mut theme.text, "text", parsed.text.as_deref())?;
        apply_hex(&mut theme.muted, "muted", parsed.muted.as_deref())?;
        apply_hex(
            &mut theme.selection_fg,
            "selectionFg",
            parsed.selection_fg.as_deref(),
        )?;
        apply_hex(
            &mut theme.selection_bg,
            "selectionBg",
            parsed.selection_bg.as_deref(),
        )?;
        apply_hex(&mut theme.service, "service", parsed.service.as_deref())?;
        apply_hex(&mut theme.info, "info", parsed.info.as_deref())?;
        apply_hex(&mut theme.warning, "warning", parsed.warning.as_deref())?;
        apply_hex(&mut theme.error, "error", parsed.error.as_deref())?;
        Ok(theme)
    }

    fn to_file(&self) -> ThemeFile {
        ThemeFile {
            prompt: self.prompt.to_hex(),
            accent: self.accent.to_hex(),
            text: self.text.to_hex(),
            muted: self.muted.to_hex(),
            selection_fg: self.selection_fg.to_hex(),
            selection_bg: self.selection_bg.to_hex(),
            service: self.service.to_hex(),
            info: self.info.to_hex(),
            warning: self.warning.to_hex(),
            error: self.error.to_hex(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SharedTheme(Arc<RwLock<Theme>>);

impl SharedTheme {
    pub fn new(theme: Theme) -> Self {
        Self(Arc::new(RwLock::new(theme)))
    }

    pub fn current(&self) -> Theme {
        self.0
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn set(&self, theme: Theme) {
        *self
            .0
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = theme;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeSource {
    Bundled,
    Custom,
}

impl ThemeSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bundled => "bundled",
            Self::Custom => "custom",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeEntry {
    pub name: String,
    pub source: ThemeSource,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThemeFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    prompt: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    accent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    muted: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selection_fg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selection_bg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    service: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    info: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct ActiveTheme {
    theme: String,
}

fn apply_hex(target: &mut Color, field: &str, value: Option<&str>) -> Result<(), String> {
    if let Some(hex) = value {
        *target = Color::parse_hex(hex).map_err(|error| format!("{field}: {error}"))?;
    }

    Ok(())
}

pub fn ensure_example_theme(paths: &Paths) -> io::Result<()> {
    let dir = paths.themes();
    let example_path = dir.join(EXAMPLE_FILE_NAME);
    if example_path.exists() {
        return Ok(());
    }

    fs::create_dir_all(&dir)?;
    let example = palettes::find("catppuccin-mocha").unwrap_or_default();
    let bytes = serde_json::to_vec_pretty(&example.to_file()).map_err(io::Error::other)?;
    file::write(&example_path, bytes)
}

fn custom_theme_files(paths: &Paths) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(paths.themes()) else {
        return Vec::new();
    };

    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }

        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if file_name.starts_with('_') || file_name.starts_with('.') {
            continue;
        }

        let is_json = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
        if !is_json {
            continue;
        }

        if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
            && !stem.is_empty()
        {
            files.push((stem.to_owned(), path));
        }
    }

    files.sort_by_key(|left| left.0.to_lowercase());
    files
}

fn read_custom_theme(name: &str, path: &Path) -> Result<Theme, ThemeError> {
    let bytes = fs::read(path).map_err(|error| {
        ThemeError::Invalid(format!(
            "could not read theme file {}: {error}",
            path.display()
        ))
    })?;
    Theme::from_json(name, &bytes)
        .map_err(|error| ThemeError::Invalid(format!("theme {name} ({}): {error}", path.display())))
}

pub fn list(paths: &Paths) -> Vec<ThemeEntry> {
    let mut custom = Vec::new();
    for (name, path) in custom_theme_files(paths) {
        match read_custom_theme(&name, &path) {
            Ok(_) => custom.push(ThemeEntry {
                name,
                source: ThemeSource::Custom,
            }),
            Err(error) => tracing::warn!("{error}"),
        }
    }

    let is_overridden = |name: &str| {
        custom
            .iter()
            .any(|entry| entry.name.eq_ignore_ascii_case(name))
    };
    let mut entries = Vec::new();
    if !is_overridden(DEFAULT_THEME_NAME) {
        entries.push(ThemeEntry {
            name: DEFAULT_THEME_NAME.to_owned(),
            source: ThemeSource::Bundled,
        });
    }

    for name in palettes::names() {
        if !is_overridden(name) {
            entries.push(ThemeEntry {
                name: name.to_owned(),
                source: ThemeSource::Bundled,
            });
        }
    }

    entries.extend(custom);
    entries
}

pub fn load(paths: &Paths, name: &str) -> Result<(Theme, ThemeSource), ThemeError> {
    if let Some((stem, path)) = custom_theme_files(paths)
        .into_iter()
        .find(|(stem, _)| stem.eq_ignore_ascii_case(name))
    {
        return read_custom_theme(&stem, &path).map(|theme| (theme, ThemeSource::Custom));
    }

    if name.eq_ignore_ascii_case(DEFAULT_THEME_NAME) {
        return Ok((Theme::default(), ThemeSource::Bundled));
    }

    palettes::find(name)
        .map(|theme| (theme, ThemeSource::Bundled))
        .ok_or_else(|| ThemeError::NotFound(name.to_owned()))
}

pub fn load_active(paths: &Paths) -> (Theme, Option<String>) {
    let theme_file = paths.theme_file();
    let contents = match fs::read(&theme_file) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return (Theme::default(), None);
        }
        Err(error) => {
            return (
                Theme::default(),
                Some(format!(
                    "could not read {}: {error}; using default theme",
                    theme_file.display()
                )),
            );
        }
    };

    let active: ActiveTheme = match serde_json::from_slice(&contents) {
        Ok(active) => active,
        Err(error) => {
            return (
                Theme::default(),
                Some(format!(
                    "could not parse {}: {error}; using default theme",
                    theme_file.display()
                )),
            );
        }
    };

    match load(paths, &active.theme) {
        Ok((theme, _)) => (theme, None),
        Err(error) => (
            Theme::default(),
            Some(format!("{error}; using default theme")),
        ),
    }
}

pub fn save_active(paths: &Paths, name: &str) -> io::Result<()> {
    let theme_file = paths.theme_file();
    if let Some(directory) = theme_file
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
    {
        fs::create_dir_all(directory)?;
    }

    let bytes = serde_json::to_vec_pretty(&ActiveTheme {
        theme: name.to_owned(),
    })
    .map_err(io::Error::other)?;
    file::write(&theme_file, bytes)
}
