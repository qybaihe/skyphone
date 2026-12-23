//! Binary stdout of the iPhone USB worker. Independent of the Windows transport.
use anyhow::{ensure, Context, Result};
use tokio::io::{AsyncRead, AsyncReadExt};

pub(super) const TAG_OK: u8 = 0;
pub(super) const TAG_ERR: u8 = 1;
pub(super) const TAG_FRAME: u8 = 2;
pub(super) const TAG_STREAM_ERR: u8 = 3;
const MAX_PAYLOAD: usize = 16 * 1024 * 1024;

pub(super) async fn read_packet(reader: &mut (impl AsyncRead + Unpin)) -> Result<(u8, Vec<u8>)> {
    let mut header = [0; 5];
    reader
        .read_exact(&mut header)
        .await
        .context("worker disconnected while reading header")?;
    let tag = header[0];
    let size = u32::from_le_bytes(header[1..].try_into().unwrap()) as usize;
    ensure!(
        matches!(tag, TAG_OK | TAG_ERR | TAG_FRAME | TAG_STREAM_ERR),
        "invalid packet tag {tag}"
    );
    ensure!(size <= MAX_PAYLOAD, "oversized packet ({size} bytes)");
    let mut payload = vec![0; size];
    reader
        .read_exact(&mut payload)
        .await
        .context("worker disconnected during payload")?;
    Ok((tag, payload))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn split_header_and_payload() {
        let (mut tx, mut rx) = tokio::io::duplex(1);
        let writer = tokio::spawn(async move {
            tx.write_all(&[TAG_ERR, 3, 0, 0, 0, 42, 43, 44])
                .await
                .unwrap();
        });
        assert_eq!(
            read_packet(&mut rx).await.unwrap(),
            (TAG_ERR, vec![42, 43, 44])
        );
        writer.await.unwrap();
    }

    #[tokio::test]
    async fn coalesced_frame_and_empty_reply_stay_separate() {
        let mut input = &[TAG_FRAME, 2, 0, 0, 0, 0xff, 0xd8, TAG_OK, 0, 0, 0, 0][..];
        assert_eq!(
            read_packet(&mut input).await.unwrap(),
            (TAG_FRAME, vec![0xff, 0xd8])
        );
        assert_eq!(read_packet(&mut input).await.unwrap(), (TAG_OK, vec![]));
        assert!(input.is_empty());
    }

    #[tokio::test]
    async fn rejects_invalid_packets_before_allocation_and_detects_truncation() {
        for (mut data, reason) in [
            (&[TAG_OK, 1, 0, 0, 1][..], "oversized"),
            (&[4, 1, 0, 0, 0], "invalid packet tag"),
            (&[TAG_FRAME, 1, 0], "header"),
            (&[TAG_FRAME, 3, 0, 0, 0, 255], "payload"),
        ] {
            let err = read_packet(&mut data).await.unwrap_err();
            assert!(err.to_string().contains(reason), "{err}");
        }
    }
}
