use kiri_core::launch::java::parse_major_version;

#[test]
fn legacy_version_numbers_start_after_the_leading_one() {
    assert_eq!(
        parse_major_version("java version \"1.8.0_292\"\nJava(TM) SE Runtime Environment"),
        Some(8)
    );
}

#[test]
fn modern_version_numbers_start_with_the_major_version() {
    assert_eq!(
        parse_major_version("openjdk version \"17.0.1\" 2021-10-19"),
        Some(17)
    );
    assert_eq!(
        parse_major_version("openjdk version \"25.0.4.1\" 2026-08-18"),
        Some(25)
    );
}

#[test]
fn version_without_minor_part_is_read() {
    assert_eq!(
        parse_major_version("openjdk version \"21\" 2023-09-19"),
        Some(21)
    );
}

#[test]
fn pre_release_suffix_is_ignored() {
    assert_eq!(
        parse_major_version("openjdk version \"22-ea\" 2024-03-19"),
        Some(22)
    );
    assert_eq!(parse_major_version("openjdk version \"21+35\""), Some(21));
}

#[test]
fn output_without_a_quoted_version_is_rejected() {
    assert_eq!(parse_major_version("command not found"), None);
    assert_eq!(parse_major_version(""), None);
    assert_eq!(parse_major_version("version \"abc\""), None);
}

#[cfg(unix)]
mod find {
    use std::{
        env,
        ffi::OsString,
        fs,
        os::unix::fs::PermissionsExt,
        path::{Path, PathBuf},
        sync::OnceLock,
    };

    use kiri_core::{Error, launch::java};

    use crate::common::fresh_dir;

    fn write_java(directory: &Path, script_body: &str) -> PathBuf {
        fs::create_dir_all(directory).unwrap();
        let executable = directory.join("java");
        fs::write(&executable, format!("#!/bin/sh\n{script_body}\n")).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
        executable
    }

    fn write_java_reporting(directory: &Path, version: &str) -> PathBuf {
        write_java(
            directory,
            &format!("echo 'openjdk version \"{version}\"' >&2"),
        )
    }

    fn path_of(directories: &[&Path]) -> OsString {
        env::join_paths(directories).unwrap()
    }

    async fn script_lock() -> tokio::sync::MutexGuard<'static, ()> {
        static SCRIPT_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
        SCRIPT_LOCK
            .get_or_init(|| tokio::sync::Mutex::new(()))
            .lock()
            .await
    }

    #[tokio::test]
    async fn java_home_is_preferred_when_it_matches() {
        let _guard = script_lock().await;
        let dir = fresh_dir("java-home-first");
        let home_java = write_java_reporting(&dir.join("home/bin"), "17.0.1");
        write_java_reporting(&dir.join("path"), "17.0.2");

        let found = java::find(
            Some(dir.join("home").as_os_str()),
            Some(&path_of(&[&dir.join("path")])),
            17,
        )
        .await
        .unwrap();

        assert_eq!(found.executable, home_java);
        assert_eq!(found.major_version, 17);
    }

    #[tokio::test]
    async fn a_later_path_entry_wins_when_only_it_matches() {
        let _guard = script_lock().await;
        let dir = fresh_dir("java-later-match");
        write_java_reporting(&dir.join("first"), "25.0.4");
        let matching = write_java_reporting(&dir.join("second"), "1.8.0_292");

        let found = java::find(
            None,
            Some(&path_of(&[&dir.join("first"), &dir.join("second")])),
            8,
        )
        .await
        .unwrap();

        assert_eq!(found.executable, matching);
        assert_eq!(found.major_version, 8);
    }

    #[tokio::test]
    async fn the_first_working_java_is_the_fallback_when_none_matches() {
        let _guard = script_lock().await;
        let dir = fresh_dir("java-fallback");
        let first = write_java_reporting(&dir.join("first"), "25.0.4");
        write_java_reporting(&dir.join("second"), "21.0.1");

        let found = java::find(
            None,
            Some(&path_of(&[&dir.join("first"), &dir.join("second")])),
            8,
        )
        .await
        .unwrap();

        assert_eq!(found.executable, first);
        assert_eq!(found.major_version, 25);
    }

    #[tokio::test]
    async fn broken_candidates_are_skipped() {
        let _guard = script_lock().await;
        let dir = fresh_dir("java-broken");
        write_java(&dir.join("failing"), "exit 1");
        write_java(&dir.join("garbage"), "echo 'hello' >&2");
        let working = write_java_reporting(&dir.join("working"), "21.0.1");

        let found = java::find(
            None,
            Some(&path_of(&[
                &dir.join("missing"),
                &dir.join("failing"),
                &dir.join("garbage"),
                &dir.join("working"),
            ])),
            21,
        )
        .await
        .unwrap();

        assert_eq!(found.executable, working);
    }

    #[tokio::test]
    async fn no_candidates_is_java_not_found() {
        let dir = fresh_dir("java-none");

        let error = java::find(None, Some(&path_of(&[&dir.join("empty")])), 17)
            .await
            .unwrap_err();

        assert!(matches!(error, Error::JavaNotFound));
    }

    #[tokio::test]
    async fn missing_environment_is_java_not_found() {
        let error = java::find(None, None, 17).await.unwrap_err();

        assert!(matches!(error, Error::JavaNotFound));
    }
}
