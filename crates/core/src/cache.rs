use std::{fs, io, path::Path, time::Duration};

use serde::de::DeserializeOwned;

use crate::{
    error::{Error, Result},
    file,
};

struct Cached<T> {
    value: T,
    age: Duration,
}

/// Returns the cached document if it is younger than `max_age`. Otherwise fetches
/// it, falling back to the older cached copy when the fetch fails.
pub async fn load_or_fetch<T: DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    cache_file: &Path,
    max_age: Duration,
) -> Result<T> {
    load_or_fetch_with(client, url, cache_file, max_age, |bytes| {
        Ok(serde_json::from_slice(bytes)?)
    })
    .await
}

/// Returns the cached document if it is younger than `max_age`, parsed by `parse`.
pub async fn load_or_fetch_with<T>(
    client: &reqwest::Client,
    url: &str,
    cache_file: &Path,
    max_age: Duration,
    parse: impl Fn(&[u8]) -> Result<T>,
) -> Result<T> {
    match read_cached(cache_file, &parse).await {
        Some(Cached { value, age }) if age < max_age => Ok(value),
        stale => fetch_and_store(client, url, cache_file, &parse)
            .await
            .or_else(|error| match stale {
                Some(Cached { value, .. }) => {
                    tracing::warn!(%error, "using stale cache {}", cache_file.display());
                    Ok(value)
                }
                None => Err(error),
            }),
    }
}

async fn read_cached<T>(
    cache_file: &Path,
    parse: &impl Fn(&[u8]) -> Result<T>,
) -> Option<Cached<T>> {
    let age = tokio::fs::metadata(cache_file)
        .await
        .ok()?
        .modified()
        .ok()?
        .elapsed()
        .unwrap_or_default();
    let bytes = tokio::fs::read(cache_file).await.ok()?;

    match parse(&bytes) {
        Ok(value) => Some(Cached { value, age }),
        Err(error) => {
            tracing::warn!(%error, "corrupt cache {}", cache_file.display());
            let _ = file::move_aside(cache_file);
            None
        }
    }
}

async fn fetch_and_store<T>(
    client: &reqwest::Client,
    url: &str,
    cache_file: &Path,
    parse: &impl Fn(&[u8]) -> Result<T>,
) -> Result<T> {
    let bytes = async {
        client
            .get(url)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await
    }
    .await
    .map_err(|source| Error::http(url, source))?;
    let value = parse(&bytes)?;

    if let Err(error) = store(cache_file, &bytes) {
        tracing::warn!(%error, "cannot write cache {}", cache_file.display());
    }

    Ok(value)
}

fn store(cache_file: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = cache_file.parent() {
        fs::create_dir_all(parent)?;
    }

    file::write(cache_file, bytes)
}
