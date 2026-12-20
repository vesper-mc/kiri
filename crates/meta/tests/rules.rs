use kiri_meta::{
    rules::{Environment, allows},
    version::Rule,
};

const LINUX: Environment = Environment {
    os: "linux",
    arch: "x86_64",
    features: &[],
};

fn rules(json: &str) -> Vec<Rule> {
    serde_json::from_str(json).unwrap()
}

#[test]
fn no_rules_allow() {
    assert!(allows(&[], &LINUX));
}

#[test]
fn allow_for_another_os_does_not_apply() {
    let rules = rules(r#"[{"action": "allow", "os": {"name": "osx"}}]"#);

    assert!(!allows(&rules, &LINUX));
}

#[test]
fn allow_for_this_os_applies() {
    let rules = rules(r#"[{"action": "allow", "os": {"name": "linux"}}]"#);

    assert!(allows(&rules, &LINUX));
}

#[test]
fn later_disallow_overrides_a_general_allow() {
    let rules = rules(r#"[{"action": "allow"}, {"action": "disallow", "os": {"name": "linux"}}]"#);

    assert!(!allows(&rules, &LINUX));
}

#[test]
fn disallow_for_another_os_leaves_the_general_allow() {
    let rules = rules(r#"[{"action": "allow"}, {"action": "disallow", "os": {"name": "osx"}}]"#);

    assert!(allows(&rules, &LINUX));
}

#[test]
fn os_version_is_ignored() {
    let rules = rules(r#"[{"action": "allow", "os": {"name": "linux", "version": "^10\\."}}]"#);

    assert!(allows(&rules, &LINUX));
}

#[test]
fn arch_must_match() {
    let rules = rules(r#"[{"action": "allow", "os": {"name": "linux", "arch": "arm64"}}]"#);
    let arm = Environment {
        arch: "arm64",
        ..LINUX
    };

    assert!(!allows(&rules, &LINUX));
    assert!(allows(&rules, &arm));
}

#[test]
fn feature_rule_needs_the_feature_to_be_enabled() {
    let rules = rules(r#"[{"action": "allow", "features": {"has_custom_resolution": true}}]"#);
    let with_resolution = Environment {
        features: &["has_custom_resolution"],
        ..LINUX
    };

    assert!(!allows(&rules, &LINUX));
    assert!(allows(&rules, &with_resolution));
}

#[test]
fn feature_rule_for_false_applies_when_the_feature_is_off() {
    let rules = rules(r#"[{"action": "allow", "features": {"is_demo_user": false}}]"#);

    assert!(allows(&rules, &LINUX));
}

#[test]
fn host_uses_mojang_os_names() {
    assert!(["linux", "windows", "osx"].contains(&Environment::host().os));
}

#[test]
fn with_features_borrows_a_runtime_slice() {
    let rules = rules(
        r#"[{"action": "allow", "features": {"is_demo_user": true, "has_custom_resolution": true}}]"#,
    );
    let active = vec!["is_demo_user", "has_custom_resolution"];
    let env = LINUX.with_features(&active);

    assert_eq!(env.os, LINUX.os);
    assert_eq!(env.arch, LINUX.arch);
    assert!(allows(&rules, &env));
}
