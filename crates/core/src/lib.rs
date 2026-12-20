pub mod account;
pub mod account_registry;
pub mod assets;
pub mod cache;
pub mod codec;
pub mod config;
pub mod download;
pub mod error;
pub mod event;
pub mod fabric;
pub mod file;
pub mod forge;
pub mod http;
pub mod install;
pub mod instance;
pub mod java;
pub mod launch;
pub mod launcher;
pub mod libraries;
pub mod loader;
pub mod login;
pub mod machine;
pub mod maven;
pub mod microsoft;
pub mod nameable;
pub mod natives;
pub mod paths;
pub mod profile;
pub mod registry;
pub mod rules;
pub mod runtime;
pub mod secret;
pub mod template;
pub mod time;
pub mod versions;

pub use error::{Error, Result};

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
