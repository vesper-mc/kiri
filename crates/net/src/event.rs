use tokio::sync::mpsc::UnboundedSender;

pub type EventSender = UnboundedSender<Event>;

/// `DownloadsPlanned` can arrive several times and the totals add up. Documents fetched
/// by `read_or_download` are not planned. Bytes of files already on disk are only in `FileSkipped`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    DownloadsPlanned { files: usize, total_size: u64 },
    BytesDownloaded { bytes: u64 },
    BytesDiscarded { bytes: u64 },
    FileSkipped { size: u64 },
    FileDownloaded,
}
