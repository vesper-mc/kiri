/// An identifier of this installation of the operating system, `None` when it cannot be read.
pub fn id() -> Option<Vec<u8>> {
    let id = read()?;
    let trimmed = id.trim_ascii();
    (!trimmed.is_empty()).then(|| trimmed.to_vec())
}

#[cfg(target_os = "linux")]
fn read() -> Option<Vec<u8>> {
    ["/etc/machine-id", "/var/lib/dbus/machine-id"]
        .into_iter()
        .find_map(|path| std::fs::read(path).ok())
}

#[cfg(target_os = "macos")]
fn read() -> Option<Vec<u8>> {
    use std::process::Command;

    let output = Command::new("ioreg")
        .args(["-rd1", "-c", "IOPlatformExpertDevice"])
        .output()
        .ok()?;
    let listing = String::from_utf8(output.stdout).ok()?;
    let line = listing
        .lines()
        .find(|line| line.contains("IOPlatformUUID"))?;
    line.rsplit('"').nth(1).map(|uuid| uuid.as_bytes().to_vec())
}

#[cfg(windows)]
fn read() -> Option<Vec<u8>> {
    use std::process::Command;

    let output = Command::new("reg")
        .args([
            "query",
            r"HKLM\SOFTWARE\Microsoft\Cryptography",
            "/v",
            "MachineGuid",
        ])
        .output()
        .ok()?;
    let listing = String::from_utf8(output.stdout).ok()?;
    let line = listing.lines().find(|line| line.contains("MachineGuid"))?;
    line.split_whitespace()
        .next_back()
        .map(|guid| guid.as_bytes().to_vec())
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn read() -> Option<Vec<u8>> {
    None
}
