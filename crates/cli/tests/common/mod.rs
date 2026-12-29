#![allow(dead_code)]

use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
};

pub const MANIFEST: &str = r#"{
    "latest": { "release": "1.20.1", "snapshot": "24w14a" },
    "versions": [
        { "id": "24w14a", "type": "snapshot", "url": "https://example.invalid/a.json",
          "sha1": "0000000000000000000000000000000000000000", "releaseTime": "2024-04-03T12:00:00+00:00" },
        { "id": "1.20.1", "type": "release", "url": "https://example.invalid/b.json",
          "sha1": "1111111111111111111111111111111111111111", "releaseTime": "2023-06-12T13:25:51+00:00" },
        { "id": "b1.7.3", "type": "old_beta", "url": "https://example.invalid/c.json",
          "sha1": "2222222222222222222222222222222222222222", "releaseTime": "2011-07-08T00:00:00+00:00" }
    ]
}"#;

pub fn data_home_with_manifest(test: &str) -> std::path::PathBuf {
    let data_home = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = fs::remove_dir_all(&data_home);
    fs::create_dir_all(data_home.join("kiri/cache")).unwrap();
    fs::write(
        data_home.join("kiri/cache/version_manifest_v2.json"),
        MANIFEST,
    )
    .unwrap();
    data_home
}

pub fn kiri(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kiri"))
        .args(args)
        .output()
        .unwrap()
}

pub fn kiri_with_fresh_manifest_cache(test: &str, args: &[&str]) -> Output {
    let data_home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
    let cache = data_home.join("kiri").join("cache");
    let _ = fs::remove_dir_all(&data_home);
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join("version_manifest_v2.json"), MANIFEST).unwrap();

    Command::new(env!("CARGO_BIN_EXE_kiri"))
        .args(args)
        .env("KIRI_DATA_DIR", data_home.join("kiri"))
        .output()
        .unwrap()
}

pub fn serve_in_background(build: impl FnOnce(&str) -> Vec<(String, String)>) -> String {
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let responses = build(&url);
    thread::spawn(move || {
        for mut socket in listener.incoming().flatten() {
            let mut buffer = [0; 4096];
            let read = socket.read(&mut buffer).unwrap();
            let request = String::from_utf8_lossy(&buffer[..read]);
            let path = request.split_whitespace().nth(1).unwrap_or_default();
            let (status, body) = responses
                .iter()
                .find(|(route, _)| route == path)
                .map_or((404, ""), |(_, body)| (200, body.as_str()));
            let _ = write!(
                socket,
                "HTTP/1.1 {status} Test\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    url
}

pub fn sha1_hex(contents: &str) -> String {
    use sha1::{Digest, Sha1};
    hex::encode(Sha1::digest(contents))
}

pub fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone())
        .unwrap()
        .replace("\r\n", "\n")
}

pub fn forward_slashes(text: &str) -> String {
    text.replace('\\', "/")
}

pub fn shell_quote(value: &str) -> String {
    let is_plain = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    if is_plain {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

pub fn data_home_with_installable_version(test: &str) -> PathBuf {
    const CLIENT: &str = "client";
    const SERVER: &str = "server";
    const INDEX: &str = r#"{"objects": {}}"#;
    let version_json = |url: &str| {
        format!(
            r#"{{"id": "1.0", "type": "release", "mainClass": "Main", "assets": "1",
                "minecraftArguments": "--username ${{auth_player_name}} --uuid ${{auth_uuid}} --accessToken ${{auth_access_token}} --userType ${{user_type}}",
                "assetIndex": {{"id": "1", "totalSize": 1, "sha1": "{}", "size": {}, "url": "{url}/index.json"}},
                "downloads": {{"client": {{"sha1": "{}", "size": {}, "url": "{url}/client.jar"}},
                    "server": {{"sha1": "{}", "size": {}, "url": "{url}/server.jar"}}}},
                "libraries": [{{"name": "org.lwjgl:lwjgl-sdl:3.4.3", "rules": [{{"action": "disallow"}}]}}]}}"#,
            sha1_hex(INDEX),
            INDEX.len(),
            sha1_hex(CLIENT),
            CLIENT.len(),
            sha1_hex(SERVER),
            SERVER.len()
        )
    };
    let url = serve_in_background(|url| {
        vec![
            ("/1.0.json".to_owned(), version_json(url)),
            ("/index.json".to_owned(), INDEX.to_owned()),
            ("/client.jar".to_owned(), CLIENT.to_owned()),
            ("/server.jar".to_owned(), SERVER.to_owned()),
        ]
    });
    let data_home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = fs::remove_dir_all(&data_home);
    fs::create_dir_all(data_home.join("kiri/cache")).unwrap();
    fs::write(
        data_home.join("kiri/cache/version_manifest_v2.json"),
        format!(
            r#"{{"latest": {{"release": "1.0", "snapshot": "1.0"}}, "versions": [
                {{"id": "1.0", "type": "release", "url": "{url}/1.0.json", "sha1": "{}",
                  "releaseTime": "2024-01-01T00:00:00+00:00"}}]}}"#,
            sha1_hex(&version_json(&url))
        ),
    )
    .unwrap();
    data_home
}

pub fn kiri_in(data_home: &std::path::Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kiri"))
        .args(args)
        .env("KIRI_DATA_DIR", data_home.join("kiri"))
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .output()
        .unwrap()
}

pub fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).replace("\r\n", "\n")
}

#[cfg(unix)]
pub fn write_script(data_home: &std::path::Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let script = data_home.join(name);
    fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    script
}

#[cfg(unix)]
fn write_fake_command(
    data_home: &std::path::Path,
    name: &str,
    unix_body: &str,
    _windows_body: &str,
) -> PathBuf {
    write_script(data_home, name, unix_body)
}

#[cfg(windows)]
fn write_fake_command(
    data_home: &std::path::Path,
    name: &str,
    _unix_body: &str,
    windows_body: &str,
) -> PathBuf {
    let script = data_home.join(format!("{name}.cmd"));
    let body = windows_body.replace('\n', "\r\n");
    fs::write(&script, format!("@echo off\r\n{body}\r\n")).unwrap();
    script
}

pub fn write_noop_java(data_home: &std::path::Path, name: &str) -> PathBuf {
    write_fake_command(data_home, name, "true", "exit /b 0")
}

pub fn write_exit_java(data_home: &std::path::Path, name: &str, code: i32) -> PathBuf {
    write_fake_command(
        data_home,
        name,
        &format!("exit {code}"),
        &format!("exit /b {code}"),
    )
}

pub fn write_pwd_java(data_home: &std::path::Path, name: &str) -> PathBuf {
    write_fake_command(data_home, name, "pwd", "cd")
}

pub fn write_echo_args_java(data_home: &std::path::Path, name: &str) -> PathBuf {
    write_fake_command(data_home, name, "echo \"$@\"", "echo %*")
}

pub fn write_pwd_and_echo_args_java(data_home: &std::path::Path, name: &str) -> PathBuf {
    write_fake_command(data_home, name, "pwd\necho \"$@\"", "cd\necho %*")
}

pub fn write_marker_java(
    data_home: &std::path::Path,
    name: &str,
    marker: &std::path::Path,
) -> PathBuf {
    write_fake_command(
        data_home,
        name,
        &format!("touch '{}'", marker.display()),
        &format!("echo x>\"{}\"", marker.display()),
    )
}

pub fn write_wrapper_script(data_home: &std::path::Path, name: &str) -> PathBuf {
    write_fake_command(
        data_home,
        name,
        "printf 'wrapper:%s\\n' \"$*\"\nprintf 'dri:%s\\n' \"$DRI_PRIME\"\nprintf 'greeting:%s\\n' \"$GREETING\"",
        "echo wrapper:%*\necho dri:%DRI_PRIME%\necho greeting:%GREETING%",
    )
}

pub fn create_instance_with_java(data_home: &std::path::Path, java: &str, settings: &[&[&str]]) {
    create_named_instance_with_java(data_home, "main", java, settings);
}

pub fn create_named_instance_with_java(
    data_home: &std::path::Path,
    name: &str,
    java: &str,
    settings: &[&[&str]],
) {
    let java_setting = ["java", java];
    let edits = [&java_setting[..]]
        .into_iter()
        .chain(settings.iter().copied());
    let added = kiri_in(data_home, &["instance", "add", name, "1.0"]);
    assert!(added.status.success(), "{}", stderr(&added));
    for setting in edits {
        let args: Vec<&str> = ["instance", "edit", name]
            .into_iter()
            .chain(setting.iter().copied())
            .collect();
        let edited = kiri_in(data_home, &args);
        assert!(edited.status.success(), "{}", stderr(&edited));
    }
}

pub fn create_server_with_java(data_home: &std::path::Path, java: &str) {
    for args in [
        &["instance", "add-server", "server", "1.0"][..],
        &["instance", "edit", "server", "java", java],
    ] {
        let output = kiri_in(data_home, args);
        assert!(output.status.success(), "{}", stderr(&output));
    }
}

pub fn accept_eula(data_home: &std::path::Path, instance: &str) {
    let game_dir = instance_dir(data_home, instance).join(".minecraft");
    kiri_core::dedicated_server::eula::accept(&game_dir).unwrap();
}

pub fn kiri_with_input(data_home: &std::path::Path, input: &str) -> Output {
    use std::{io::Write, process::Stdio};

    let mut child = Command::new(env!("CARGO_BIN_EXE_kiri"))
        .env("KIRI_DATA_DIR", data_home.join("kiri"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

pub fn add_offline_account(data_home: &std::path::Path, name: &str) {
    use kiri_auth::{account::Account, registry::AccountRegistry};
    use kiri_core::paths::Paths;
    use kiri_registry::PersistedRegistry;

    let mut registry =
        AccountRegistry::load(Paths::new(data_home.join("kiri")).accounts_file()).unwrap();
    registry.add(Account::offline(name).unwrap()).unwrap();
}

pub fn add_microsoft_account(data_home: &std::path::Path, name: &str, access_token: &str) {
    use kiri_auth::{
        account::{Account, Credentials, MicrosoftCredentials},
        registry::AccountRegistry,
    };
    use kiri_core::{paths::Paths, time};
    use kiri_registry::PersistedRegistry;

    let mut registry =
        AccountRegistry::load(Paths::new(data_home.join("kiri")).accounts_file()).unwrap();
    registry
        .add(Account {
            name: name.to_owned(),
            uuid: "0123456789abcdef0123456789abcdef".to_owned(),
            credentials: Credentials::Microsoft(MicrosoftCredentials {
                client_id: "client".to_owned(),
                refresh_token: "refresh-token-value".to_owned(),
                access_token: access_token.to_owned(),
                access_token_expires_at: time::unix_seconds() + 3_600,
            }),
        })
        .unwrap();
}

pub fn stored(paths: &kiri_core::paths::Paths, name: &str) -> kiri_core::instance::Instance {
    use kiri_registry::PersistedRegistry;

    kiri_core::registry::instance::InstanceRegistry::load(paths)
        .unwrap()
        .entries()
        .get(name)
        .unwrap()
        .clone()
}

pub fn instance_dir(data_home: &std::path::Path, name: &str) -> PathBuf {
    let paths = kiri_core::paths::Paths::new(data_home.join("kiri"));
    paths.instance_dir(&stored(&paths, name).id)
}

pub fn is_instance(data_home: &std::path::Path, name: &str) -> bool {
    use kiri_registry::PersistedRegistry;

    let paths = kiri_core::paths::Paths::new(data_home.join("kiri"));
    kiri_core::registry::instance::InstanceRegistry::load(&paths)
        .unwrap()
        .entries()
        .get(name)
        .is_some()
}

#[cfg(target_os = "linux")]
const PTY_EXIT_BASE: i32 = 100;
#[cfg(target_os = "linux")]
const PTY_HARNESS: &str = r#"
import errno
import fcntl
import os
import pty
import select
import struct
import sys
import termios
import time

binary, data_home, script = sys.argv[1], sys.argv[2], sys.argv[3]
pid, master_fd = pty.fork()
if pid == 0:
    os.environ["KIRI_DATA_DIR"] = os.path.join(data_home, "kiri")
    os.environ["TERM"] = "xterm-256color"
    os.execv(binary, [binary, *sys.argv[4:]])

fcntl.ioctl(master_fd, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 80, 0, 0))
buf = bytearray()

def read_available(timeout=0.05):
    ready, _, _ = select.select([master_fd], [], [], timeout)
    if not ready:
        return False
    try:
        chunk = os.read(master_fd, 4096)
    except OSError as error:
        if error.errno == errno.EIO:
            return False
        raise
    if not chunk:
        return False
    buf.extend(chunk)
    return True

def wait_for(needle, start=0, timeout=5.0):
    target = needle.encode("utf-8") if isinstance(needle, str) else needle
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        pos = buf.find(target, start)
        if pos != -1:
            return pos + len(target)
        read_available(0.05)
    raise AssertionError(f"timed out waiting for {needle!r} in:\n{buf[start:].decode('utf-8', 'replace')}")

def send(data):
    os.write(master_fd, data)

exec(script, globals())

deadline = time.monotonic() + 5.0
while time.monotonic() < deadline:
    finished_pid, status = os.waitpid(pid, os.WNOHANG)
    if finished_pid == pid:
        break
    read_available(0.05)
else:
    os.kill(pid, 9)
    _, status = os.waitpid(pid, 0)

os.close(master_fd)
sys.stdout.buffer.write(buf)
sys.exit(100 + os.waitstatus_to_exitcode(status))
"#;

/// Runs `kiri` in a terminal and `script` (Python, with `wait_for` and `send`) against it.
#[cfg(target_os = "linux")]
pub fn run_pty(data_home: &std::path::Path, args: &[&str], script: &str) -> (i32, String) {
    let output = Command::new("python3")
        .args(["-c", PTY_HARNESS, env!("CARGO_BIN_EXE_kiri")])
        .arg(data_home)
        .arg(script)
        .args(args)
        .output()
        .expect("python3 is required for PTY tests");
    let code = output.status.code().unwrap_or(-1);
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        code >= PTY_EXIT_BASE,
        "PTY harness failed (code {code})\nstdout:\n{text}\nstderr:\n{}",
        stderr(&output)
    );
    (code - PTY_EXIT_BASE, text)
}
