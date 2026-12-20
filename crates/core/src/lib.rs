pub mod backup;
pub mod config;
pub mod error;
pub mod install;
pub mod instance;
pub mod launch;
pub mod launcher;
pub mod paths;
pub mod registry;
pub mod time;

pub use error::{Error, Result};

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
