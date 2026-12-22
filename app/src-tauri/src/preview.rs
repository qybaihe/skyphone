use std::io::Cursor;
use std::time::{Duration, Instant};

use image::codecs::jpeg::JpegEncoder;
use image::ImageFormat;
use openh264::decoder::{Decoder, DecoderConfig};
use openh264::formats::YUVSource;
use openh264::OpenH264API;
use skyphone::scrcpy::VideoCodec;
use skyphone::skydive::EncodedVideoFrame;

const MIN_FRAME_INTERVAL: Duration = Duration::from_millis(14);
const PREVIEW_MAX_LONG_EDGE: u32 = 1056;

#[derive(Debug, Clone)]
pub struct DecodedPreview {
    pub width: u32,
    pub height: u32,
    pub jpeg: Vec<u8>,
}

/// Stateful preview decoder shared by Android (scrcpy H.264 Annex-B) and iOS (WDA MJPEG / PNG).
pub struct PreviewDecoder {
    h264: Option<Decoder>,
    last_size: Option<(u32, u32)>,
    last_emit: Option<Instant>,
    rgb_buf: Vec<u8>,
}

impl Default for PreviewDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl PreviewDecoder {
    pub fn new() -> Self {
        Self {
            h264: None,
            last_size: None,
            last_emit: None,
            rgb_buf: Vec::new(),
        }
    }

    fn should_emit(&mut self, now: Instant, keyframe: bool) -> bool {
        should_emit_at(&mut self.last_emit, now, keyframe)
    }

    pub fn accept_encoded(&mut self, frame: EncodedVideoFrame) -> Option<DecodedPreview> {
        if frame.codec != VideoCodec::H264 {
            return None;
        }
        if self.h264.is_none() {
            let cfg = DecoderConfig::new();
            self.h264 = Decoder::with_api_config(OpenH264API::from_source(), cfg).ok();
        }
        let decoder = self.h264.as_mut()?;
        let mut out = None;
        match decoder.decode(&frame.data) {
            Ok(Some(yuv)) => {
                let (w, h) = yuv.dimensions();
                let (w, h) = (w as u32, h as u32);
                if w == 0 || h == 0 {
                    return None;
                }
                self.last_size = Some((w, h));
                if !should_emit_at(&mut self.last_emit, Instant::now(), frame.keyframe) {
                    return None;
                }
                self.rgb_buf.resize(yuv.rgb8_len(), 0);
                yuv.write_rgb8(&mut self.rgb_buf);
                if let Some(jpeg) = encode_jpeg_rgb(w, h, &self.rgb_buf) {
                    out = Some(DecodedPreview {
                        width: w,
                        height: h,
                        jpeg,
                    });
                }
            }
            Ok(None) => {}
            Err(_) => {
                // Reset decoder on bitstream discontinuity (e.g. encoder restart / rotation).
                self.h264 = None;
            }
        }
        out
    }

    pub fn accept_image(&mut self, bytes: &[u8], is_jpeg: bool) -> Option<DecodedPreview> {
        self.accept_image_at(bytes, is_jpeg, Instant::now())
    }

    fn accept_image_at(
        &mut self,
        bytes: &[u8],
        is_jpeg: bool,
        now: Instant,
    ) -> Option<DecodedPreview> {
        if bytes.len() > 16 * 1024 * 1024 {
            return None;
        }
        if !self.should_emit(now, false) {
            return None;
        }
        if is_jpeg {
            // Fast path: already-sized JPEG (e.g. Windows USB worker) skips decode + re-encode.
            if let Ok((src_w, src_h)) =
                image::ImageReader::with_format(Cursor::new(bytes), ImageFormat::Jpeg)
                    .into_dimensions()
            {
                if src_w > 0 && src_h > 0 && src_w.max(src_h) <= PREVIEW_MAX_LONG_EDGE {
                    return Some(DecodedPreview {
                        width: src_w,
                        height: src_h,
                        jpeg: bytes.to_vec(),
                    });
                }
            }
        }
        let format = if is_jpeg {
            ImageFormat::Jpeg
        } else {
            ImageFormat::Png
        };
        let reader = image::ImageReader::with_format(Cursor::new(bytes), format);
        let img = reader.decode().ok()?.to_rgb8();
        let (src_w, src_h) = img.dimensions();
        let (dst_w, dst_h) =
            skyphone::geometry::compute_stream_size(src_w, src_h, PREVIEW_MAX_LONG_EDGE);
        let resized = if (src_w, src_h) == (dst_w, dst_h) {
            img
        } else {
            image::imageops::resize(&img, dst_w, dst_h, image::imageops::FilterType::Triangle)
        };
        let jpeg = encode_jpeg_rgb(dst_w, dst_h, resized.as_raw())?;
        Some(DecodedPreview {
            width: dst_w,
            height: dst_h,
            jpeg,
        })
    }
}

fn should_emit_at(last_emit: &mut Option<Instant>, now: Instant, keyframe: bool) -> bool {
    if !keyframe {
        if let Some(last) = *last_emit {
            if now.saturating_duration_since(last) < MIN_FRAME_INTERVAL {
                return false;
            }
        }
    }
    *last_emit = Some(now);
    true
}

pub fn encode_jpeg_rgb(width: u32, height: u32, rgb: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity((width as usize * height as usize) / 4);
    let mut encoder = JpegEncoder::new_with_quality(&mut out, 78);
    encoder
        .encode(rgb, width, height, image::ExtendedColorType::Rgb8)
        .ok()?;
    Some(out)
}

/// Keep H.264 reference frames in order without blocking the video reader.
/// Independently decodable images can replace the entire queue.
#[derive(Clone)]
pub struct PreviewMailbox {
    slot: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<PreviewSlot>>>,
    ready: std::sync::mpsc::SyncSender<()>,
}

enum PreviewSlot {
    H264(EncodedVideoFrame),
    Image(Vec<u8>, bool),
}

impl PreviewMailbox {
    fn push(&self, frame: PreviewSlot) {
        let mut queue = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        if !matches!(&frame, PreviewSlot::H264(f) if !f.keyframe) {
            queue.clear();
        }
        if queue.len() >= 12 {
            return;
        }
        queue.push_back(frame);
        drop(queue);
        // A pending notification already covers the newest frame.
        let _ = self.ready.try_send(());
    }

    pub fn push_h264(&self, frame: EncodedVideoFrame) {
        self.push(PreviewSlot::H264(frame));
    }

    pub fn push_image(&self, bytes: &[u8], is_jpeg: bool) {
        self.push(PreviewSlot::Image(bytes.to_vec(), is_jpeg));
    }
}

pub fn spawn_preview_worker<F>(mut on_frame: F) -> PreviewMailbox
where
    F: FnMut(DecodedPreview) + Send + 'static,
{
    let (ready, notifications) = std::sync::mpsc::sync_channel(1);
    let slot = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
    let mailbox = PreviewMailbox {
        slot: slot.clone(),
        ready,
    };
    std::thread::spawn(move || {
        let mut decoder = PreviewDecoder::new();
        while notifications.recv().is_ok() {
            loop {
                let Some(item) = slot.lock().unwrap_or_else(|e| e.into_inner()).pop_front() else {
                    break;
                };
                let next = match item {
                    PreviewSlot::H264(frame) => decoder.accept_encoded(frame),
                    PreviewSlot::Image(bytes, is_jpeg) => decoder.accept_image(&bytes, is_jpeg),
                };
                if let Some(frame) = next {
                    on_frame(frame);
                }
            }
        }
    });
    mailbox
}

#[cfg(test)]
mod tests {
    use super::*;
    use openh264::encoder::{Encoder, EncoderConfig};
    use openh264::formats::{RgbSliceU8, YUVBuffer};

    #[test]
    fn preview_exits_when_last_sender_is_dropped() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let mailbox = spawn_preview_worker(move |_| {
            let _ = &tx;
        });
        let other = mailbox.clone();
        drop(mailbox);
        assert!(matches!(
            rx.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
        drop(other);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(3)),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        );
    }

    fn gradient_rgb(w: usize, h: usize) -> Vec<u8> {
        let mut out = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 3;
                out[i] = (x * 255 / w.max(1)) as u8;
                out[i + 1] = (y * 255 / h.max(1)) as u8;
                out[i + 2] = 96;
            }
        }
        out
    }

    #[test]
    fn decodes_openh264_annexb_stream_into_valid_jpeg() {
        let (w, h) = (320usize, 640usize);
        let mut encoder = Encoder::with_api_config(
            OpenH264API::from_source(),
            EncoderConfig::new().skip_frames(false),
        )
        .unwrap();
        let mut decoder = PreviewDecoder::new();
        let mut decoded_any = false;
        for _ in 0..3 {
            encoder.force_intra_frame();
            let rgb = gradient_rgb(w, h);
            let yuv = YUVBuffer::from_rgb8_source(RgbSliceU8::new(&rgb, (w, h)));
            let bits = encoder.encode(&yuv).unwrap().to_vec();
            let annexb = skyphone::media::h264::ensure_annexb(&bits);
            if let Some(preview) = decoder.accept_encoded(EncodedVideoFrame {
                codec: VideoCodec::H264,
                keyframe: true,
                data: annexb,
            }) {
                assert_eq!((preview.width, preview.height), (w as u32, h as u32));
                assert!(preview.jpeg.starts_with(&[0xFF, 0xD8]));
                assert!(preview.jpeg.ends_with(&[0xFF, 0xD9]));
                let img = image::load_from_memory(&preview.jpeg).unwrap();
                assert_eq!((img.width(), img.height()), (w as u32, h as u32));
                decoded_any = true;
                break;
            }
        }
        assert!(decoded_any, "expected at least one decoded H.264 frame");
    }

    #[test]
    fn converts_png_and_throttles_burst_frames() {
        let mut decoder = PreviewDecoder::new();
        let rgb = gradient_rgb(120, 240);
        let mut png = Vec::new();
        let img = image::RgbImage::from_raw(120, 240, rgb).unwrap();
        img.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        let t0 = Instant::now();
        let first = decoder
            .accept_image_at(&png, false, t0)
            .expect("first PNG frame");
        assert_eq!((first.width, first.height), (112, 240));
        assert!(first.jpeg.starts_with(&[0xFF, 0xD8]));
        assert!(
            decoder
                .accept_image_at(&png, false, t0 + Duration::from_millis(10))
                .is_none(),
            "burst should throttle"
        );
        assert!(
            decoder
                .accept_image_at(&png, false, t0 + Duration::from_millis(60))
                .is_some(),
            "frame after interval should be emitted"
        );
    }

    #[test]
    fn passthrough_sized_jpeg_without_reencoding() {
        let mut decoder = PreviewDecoder::new();
        let rgb = gradient_rgb(480, 1056);
        let jpeg = encode_jpeg_rgb(480, 1056, &rgb).unwrap();
        let t0 = Instant::now();
        let first = decoder
            .accept_image_at(&jpeg, true, t0)
            .expect("sized JPEG should pass through");
        assert_eq!((first.width, first.height), (480, 1056));
        assert_eq!(first.jpeg, jpeg, "sized JPEG must not be re-encoded");
        assert!(
            decoder
                .accept_image_at(&jpeg, true, t0 + Duration::from_millis(16))
                .is_some(),
            "60fps frame spacing must not be throttled"
        );
    }
}
