use kiri_net::event::Event;
use tokio::sync::mpsc::UnboundedSender;

pub type ProgressSender = UnboundedSender<Progress>;

/// The `Download` events after a `DownloadsStarted` belong to it until the next one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    DownloadsStarted,
    Download(Event),
    Installed { name: String },
}
