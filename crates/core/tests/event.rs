use kiri_core::event::{Event, EventSender};
use tokio::sync::mpsc::unbounded_channel;

#[tokio::test]
async fn events_arrive_in_the_order_they_were_sent() {
    let (sender, mut receiver): (EventSender, _) = unbounded_channel();

    sender.send(Event::BytesDownloaded { bytes: 3 }).unwrap();
    sender.send(Event::FileDownloaded).unwrap();

    assert_eq!(
        receiver.recv().await,
        Some(Event::BytesDownloaded { bytes: 3 })
    );
    assert_eq!(receiver.recv().await, Some(Event::FileDownloaded));
}
