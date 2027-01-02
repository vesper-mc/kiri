mod archive;
pub mod backup;
pub mod client;
pub mod config;
pub mod dedicated_server;
pub mod error;
pub mod game_file;
pub mod game_lock;
pub mod game_process;
pub mod game_run;
pub mod install;
pub mod instance;
pub mod java;
pub mod launch;
pub mod launcher;
pub mod manifest;
pub mod options;
pub mod other_launcher;
pub mod paths;
pub mod registry;
pub mod running;
pub mod server;
pub mod time;
pub mod world;

pub use error::{Error, Result};

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
