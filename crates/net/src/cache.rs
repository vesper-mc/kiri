use std::{fs, io, path::Path, time::Duration};

use serde::de::DeserializeOwned;
use tokio::io::AsyncReadExt;

use crate::error::{Error, Result};

struct Cached<T> {
    value: T,
    age: Duration,
}

/// Uses cache if younger than max_age; falls back to stale cache on fetch error.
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
    let mut file = tokio::fs::File::open(cache_file).await.ok()?;
    let age = file
        .metadata()
        .await
        .ok()?
        .modified()
        .ok()?
        .elapsed()
        .unwrap_or_default();
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).await.ok()?;

    match parse(&bytes) {
        Ok(value) => Some(Cached { value, age }),
        Err(error) => {
            tracing::warn!(%error, "corrupt cache {}", cache_file.display());
            let _ = kiri_fs::move_aside(cache_file);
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

    let cache_path = cache_file.to_path_buf();
    let stored = tokio::task::spawn_blocking(move || store(&cache_path, &bytes)).await;
    match stored {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            tracing::warn!(%error, "cannot write cache {}", cache_file.display());
        }
        Err(error) => {
            tracing::warn!(%error, "cannot write cache {}", cache_file.display());
        }
    }

    Ok(value)
}

fn store(cache_file: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = cache_file.parent() {
        fs::create_dir_all(parent)?;
    }

    kiri_fs::write(cache_file, bytes)
}
