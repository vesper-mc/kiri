use crate::error::{self, Result};

pub use reqwest::{Client, Error};

pub fn client() -> Result<Client> {
    Client::builder()
        .user_agent(concat!(
            "kiri/",
            env!("CARGO_PKG_VERSION"),
            " (",
            env!("CARGO_PKG_REPOSITORY"),
            ")"
        ))
        .build()
        .map_err(error::Error::HttpClient)
}
