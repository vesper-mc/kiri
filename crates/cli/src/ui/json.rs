use std::{
    io::{self, Write},
    path::Path,
};

use anyhow::Result;
use serde::Serialize;

pub fn print<T: Serialize>(value: &T) -> Result<()> {
    let encoded = serde_json::to_string(value)?;
    let mut out = io::stdout().lock();
    out.write_all(encoded.as_bytes())?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}

pub fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
