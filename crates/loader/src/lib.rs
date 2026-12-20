pub mod error;
pub mod fabric;
pub mod forge;
pub mod neoforge;
pub mod paths;
pub mod quilt;

use kiri_meta::{libraries, rules::Environment, version::Library};
use kiri_net::{
    download::{Download, download_all},
    event::EventSender,
};

pub use error::{Error, Result};
pub use paths::LoaderPaths;

pub(crate) async fn install_libraries(
    client: &reqwest::Client,
    paths: &LoaderPaths,
    events: &EventSender,
    environment: &Environment<'_>,
    libraries: &[Library],
) -> Result<()> {
    let mut downloads: Vec<Download<'_>> =
        libraries::resolve_downloads(libraries, environment, &paths.libraries())?
            .into_iter()
            .map(|download| Download {
                url: download.url,
                path: download.path,
                sha1: download.sha1,
                size: download.size,
            })
            .collect();
    downloads.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    downloads.dedup_by(|left, right| left.path == right.path);
    Ok(download_all(client, &downloads, events).await?)
}
