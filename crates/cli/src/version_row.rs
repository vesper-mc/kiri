use std::fmt;

use kiri_meta::manifest::{VersionEntry, VersionKind};

use crate::theme::Theme;

/// `id  type  release date`, the line `versions` prints for an entry.
pub struct VersionRow<'a>(pub &'a VersionEntry);

impl VersionRow<'_> {
    pub fn styled(&self, theme: &Theme, colored: bool) -> String {
        if !colored {
            return self.to_string();
        }

        let entry = self.0;
        let style = theme.style(true);
        let id = format!("{:<24}", entry.id);
        let kind_text = format!("{:<10}", entry.kind);
        let kind = match entry.kind {
            VersionKind::Release => style.info(&kind_text),
            VersionKind::Snapshot => style.warning(&kind_text),
            VersionKind::OldBeta | VersionKind::OldAlpha => style.muted(&kind_text),
        };
        let date = entry.release_time.split('T').next().unwrap_or_default();
        format!("{} {kind} {}", style.accent(&id), style.muted(date))
    }
}

impl fmt::Display for VersionRow<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entry = self.0;
        let date = entry.release_time.split('T').next().unwrap_or_default();
        write!(formatter, "{:<24} {:<10} {date}", entry.id, entry.kind)
    }
}
