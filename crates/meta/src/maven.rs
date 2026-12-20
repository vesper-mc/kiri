use std::{borrow::Cow, error, fmt};

const DEFAULT_EXTENSION: &str = "jar";
const LEGACY_FORGE_MAVEN_HTTP: &str = "http://files.minecraftforge.net/maven";
const LEGACY_FORGE_MAVEN_HTTPS: &str = "https://files.minecraftforge.net/maven";
const FORGE_MAVEN: &str = "https://maven.minecraftforge.net";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InvalidMavenCoordinate {
    pub coordinate: String,
}

impl fmt::Display for InvalidMavenCoordinate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid Maven coordinate: {}", self.coordinate)
    }
}

impl error::Error for InvalidMavenCoordinate {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MavenCoordinate<'a> {
    pub group: &'a str,
    pub artifact: &'a str,
    pub version: &'a str,
    pub classifier: Option<&'a str>,
    pub extension: &'a str,
}

impl<'a> MavenCoordinate<'a> {
    pub fn parse(coordinate: &'a str) -> Result<Self, InvalidMavenCoordinate> {
        let invalid = || InvalidMavenCoordinate {
            coordinate: coordinate.to_owned(),
        };
        let (coords, extension) = match coordinate.split_once('@') {
            Some((coords, extension)) => (coords, extension),
            None => (coordinate, DEFAULT_EXTENSION),
        };
        let mut parts = coords.split(':');
        let group = parts.next().ok_or_else(invalid)?;
        let artifact = parts.next().ok_or_else(invalid)?;
        let version = parts.next().ok_or_else(invalid)?;
        let classifier = parts.next();
        if parts.next().is_some() {
            return Err(invalid());
        }

        if !group.split('.').all(is_safe_segment)
            || !is_safe_segment(artifact)
            || !is_safe_segment(version)
            || classifier.is_some_and(|value| !is_safe_segment(value))
            || !is_safe_segment(extension)
        {
            return Err(invalid());
        }

        Ok(Self {
            group,
            artifact,
            version,
            classifier,
            extension,
        })
    }

    pub fn path(&self) -> String {
        let group_path = self.group.replace('.', "/");
        match self.classifier {
            Some(classifier) => format!(
                "{group_path}/{}/{}/{}-{}-{classifier}.{}",
                self.artifact, self.version, self.artifact, self.version, self.extension
            ),
            None => format!(
                "{group_path}/{}/{}/{}-{}.{}",
                self.artifact, self.version, self.artifact, self.version, self.extension
            ),
        }
    }

    pub fn url(&self, base_url: &str) -> String {
        format!("{}/{}", base_url.trim_end_matches('/'), self.path())
    }

    pub fn key(&self) -> (&'a str, &'a str, Option<&'a str>, &'a str) {
        (self.group, self.artifact, self.classifier, self.extension)
    }
}

pub fn normalize_repository_url(url: &str) -> Cow<'_, str> {
    if let Some(rest) = url.strip_prefix(LEGACY_FORGE_MAVEN_HTTP) {
        Cow::Owned(format!("{FORGE_MAVEN}{rest}"))
    } else if let Some(rest) = url.strip_prefix(LEGACY_FORGE_MAVEN_HTTPS) {
        Cow::Owned(format!("{FORGE_MAVEN}{rest}"))
    } else {
        Cow::Borrowed(url)
    }
}

fn is_safe_segment(segment: &str) -> bool {
    !segment.is_empty()
        && !segment.starts_with('.')
        && !segment.contains(['/', '\\', '\0'])
        && !segment.contains("..")
}
