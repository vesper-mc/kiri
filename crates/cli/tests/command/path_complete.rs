use std::{fs, path::PathBuf};

use kiri_cli::command::path_complete::suggest_paths;

fn fresh_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn lists_directories_before_files_and_hides_dotfiles() {
    let dir = fresh_dir("path-complete-basic");
    fs::create_dir(dir.join("bin")).unwrap();
    fs::write(dir.join("alpha"), "").unwrap();
    fs::write(dir.join(".hidden"), "").unwrap();
    let typed = format!("{}/", dir.display());

    let suggestions = suggest_paths(&typed);
    let texts: Vec<&str> = suggestions.iter().map(|s| s.text.as_str()).collect();

    assert_eq!(texts, vec![format!("{typed}bin/"), format!("{typed}alpha")]);
    assert_eq!(suggestions[0].description.as_deref(), Some("dir"));
    assert_eq!(suggestions[1].description, None);
}

#[test]
fn filters_by_prefix_and_shows_dotfiles_when_dot_is_typed() {
    let dir = fresh_dir("path-complete-filter");
    fs::write(dir.join("java"), "").unwrap();
    fs::write(dir.join("javac"), "").unwrap();
    fs::write(dir.join("other"), "").unwrap();
    fs::write(dir.join(".secret"), "").unwrap();

    let java = suggest_paths(&format!("{}/ja", dir.display()));
    assert_eq!(
        java.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(),
        vec![
            format!("{}/java", dir.display()),
            format!("{}/javac", dir.display()),
        ]
    );

    let hidden = suggest_paths(&format!("{}/.", dir.display()));
    assert_eq!(
        hidden.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(),
        vec![format!("{}/.secret", dir.display())]
    );
}

#[test]
fn nonexistent_directory_returns_no_suggestions() {
    assert!(suggest_paths("/no/such/kiri-test-directory/").is_empty());
}
