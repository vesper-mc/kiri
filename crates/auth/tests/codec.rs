use kiri_auth::codec::{Reader, Writer};

#[test]
fn values_read_back_in_the_order_they_were_written() {
    let mut writer = Writer::default();
    writer.u8(7).u32(70_000).u64(u64::MAX - 1).text("grüße");
    let bytes = writer.into_bytes();

    let mut reader = Reader::new(&bytes);

    assert_eq!(reader.u8(), Some(7));
    assert_eq!(reader.u32(), Some(70_000));
    assert_eq!(reader.u64(), Some(u64::MAX - 1));
    assert_eq!(reader.text().as_deref(), Some("grüße"));
    assert!(reader.is_empty());
}

#[test]
fn an_empty_text_is_kept() {
    let mut writer = Writer::default();
    writer.text("");
    let bytes = writer.into_bytes();

    assert_eq!(Reader::new(&bytes).text().as_deref(), Some(""));
}

#[test]
fn reading_past_the_end_gives_none() {
    let mut reader = Reader::new(&[1, 2, 3]);

    assert_eq!(reader.u32(), None);
    assert_eq!(Reader::new(&[]).u8(), None);
    assert_eq!(Reader::new(&[0; 7]).u64(), None);
}

#[test]
fn a_text_longer_than_the_input_gives_none() {
    let mut writer = Writer::default();
    writer.u32(100).u8(b'a');
    let bytes = writer.into_bytes();

    assert_eq!(Reader::new(&bytes).text(), None);
}

#[test]
fn a_text_that_is_not_utf8_gives_none() {
    let mut writer = Writer::default();
    writer.u32(2).u8(0xff).u8(0xfe);
    let bytes = writer.into_bytes();

    assert_eq!(Reader::new(&bytes).text(), None);
}

#[test]
fn integers_are_little_endian() {
    let mut writer = Writer::default();
    writer.u32(1);

    assert_eq!(writer.into_bytes(), [1, 0, 0, 0]);
}
