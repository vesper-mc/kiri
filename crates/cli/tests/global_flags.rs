use kiri_cli::global_flags::GlobalFlags;

fn extract(args: &[&str]) -> (GlobalFlags, Vec<String>) {
    GlobalFlags::extract(args.iter().map(|arg| (*arg).to_owned()))
}

#[test]
fn arguments_without_flags_pass_through() {
    let (flags, rest) = extract(&["instance", "list"]);

    assert_eq!(flags, GlobalFlags::default());
    assert_eq!(rest, ["instance", "list"]);
}

#[test]
fn verbosity_counts_before_and_after_the_command() {
    let (flags, rest) = extract(&["-v", "versions", "-vv"]);

    assert_eq!(flags.verbose, 3);
    assert_eq!(rest, ["versions"]);
}

#[test]
fn the_long_verbose_flag_counts_once() {
    let (flags, _) = extract(&["--verbose"]);

    assert_eq!(flags.verbose, 1);
}

#[test]
fn both_spellings_ask_for_the_version() {
    assert!(extract(&["-V"]).0.show_version);
    assert!(extract(&["versions", "--version"]).0.show_version);
    assert!(!extract(&["versions"]).0.show_version);
}

#[test]
fn json_flag_is_extracted_from_any_position() {
    let (leading, rest) = extract(&["--json", "instance", "list"]);
    assert!(leading.json);
    assert_eq!(rest, ["instance", "list"]);

    let (trailing, rest) = extract(&["-v", "versions", "--json", "-V"]);
    assert!(trailing.json);
    assert!(trailing.show_version);
    assert_eq!(trailing.verbose, 1);
    assert_eq!(rest, ["versions"]);
}
