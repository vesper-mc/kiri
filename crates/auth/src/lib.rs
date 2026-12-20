pub mod account;
pub mod codec;
pub mod error;
pub mod login;
pub mod machine;
pub mod microsoft;
pub mod registry;
pub mod secret;

use std::time::{SystemTime, UNIX_EPOCH};

pub use error::{Error, Result};

pub(crate) fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since_epoch| since_epoch.as_secs())
}
