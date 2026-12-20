use std::env::consts;

use kiri_meta::version::{Rule, RuleAction};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Environment {
    pub os: &'static str,
    pub arch: &'static str,
    pub features: &'static [&'static str],
}

impl Environment {
    /// Uses Mojang's names: `osx` for macOS and `arm64` for aarch64.
    pub fn host() -> Self {
        Self {
            os: match consts::OS {
                "macos" => "osx",
                other => other,
            },
            arch: match consts::ARCH {
                "aarch64" => "arm64",
                other => other,
            },
            features: &[],
        }
    }
}

/// The last rule that applies decides; `os.version` is ignored.
pub fn allows(rules: &[Rule], environment: &Environment) -> bool {
    rules.is_empty()
        || rules
            .iter()
            .rfind(|rule| applies(rule, environment))
            .is_some_and(|rule| rule.action == RuleAction::Allow)
}

fn applies(rule: &Rule, environment: &Environment) -> bool {
    let os_matches = rule.os.as_ref().is_none_or(|os| {
        os.name.as_deref().is_none_or(|name| name == environment.os)
            && os
                .arch
                .as_deref()
                .is_none_or(|arch| arch == environment.arch)
    });
    let features_match = rule
        .features
        .iter()
        .all(|(feature, wanted)| environment.features.contains(&feature.as_str()) == *wanted);
    os_matches && features_match
}
