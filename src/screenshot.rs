use anyhow::{Context, Result};
use serde_json::Value;

pub const MIN_CROP_DIM: u32 = 16;
pub const MAX_UPSCALE: f64 = 3.0;
const MIN_UPSCALE_STEP: f64 = 1.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomSize {
    Small,
    Medium,
    Large,
}

impl ZoomSize {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Small => "small",
            Self::Medium => "medium",
            Self::Large => "large",
        }
    }

    pub fn parse_opt(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "small" => Some(Self::Small),
            "medium" => Some(Self::Medium),
            "large" => Some(Self::Large),
            _ => None,
        }
    }

    pub fn divisor(self) -> u32 {
        match self {
            Self::Small => 6,
            Self::Medium => 3,
            Self::Large => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CropRequest {
    Rect {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    },
    Zoom {
        center_x: f64,
        center_y: f64,
        size: ZoomSize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CropPlan {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub out_width: u32,
    pub out_height: u32,
    pub scale: f64,
}

impl CropPlan {
    pub fn to_full_screen(self, local_x: f64, local_y: f64) -> (f64, f64) {
        (
            self.x as f64 + local_x / self.scale,
            self.y as f64 + local_y / self.scale,
        )
    }

    pub fn to_tap_space(
        self,
        local_x: f64,
        local_y: f64,
        full_w: u32,
        full_h: u32,
        tap_w: u32,
        tap_h: u32,
    ) -> (f64, f64) {
        let (ox, oy) = self.to_full_screen(local_x, local_y);
        (
            ox * tap_w as f64 / full_w.max(1) as f64,
            oy * tap_h as f64 / full_h.max(1) as f64,
        )
    }

    pub fn mapping_hint(self, full_w: u32, full_h: u32, tap_space: Option<(u32, u32)>) -> String {
        let scale = format_scale(self.scale);
        let base = format!(
            "crop origin=({},{}) size={}x{} of {}x{}, scale={scale} -> {}x{}. Convert cropped-image coordinates back to full-screen pixels with original_x = {} + local_x / {scale}, original_y = {} + local_y / {scale}",
            self.x, self.y, self.width, self.height, full_w, full_h, self.out_width, self.out_height, self.x, self.y,
        );
        match tap_space {
            Some((tw, th)) if tw > 0 && th > 0 => format!(
                "{base}, then to tap coordinates with tap_x = original_x * {tw} / {full_w}, tap_y = original_y * {th} / {full_h} (active stream/tap space {tw}x{th}). Do not pass local cropped coordinates directly to tap."
            ),
            _ => format!(
                "{base} before calling tap (tap uses the device stream coordinate space; scale full-screen pixels to the stream size from list_devices, and do not pass local cropped coordinates directly)."
            ),
        }
    }
}

pub fn format_scale(scale: f64) -> String {
    let s = format!("{scale:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn opt_number(args: &Value, key: &str) -> std::result::Result<Option<f64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .map(Some)
            .ok_or_else(|| format!("invalid {key}: expected a finite number")),
    }
}

pub fn parse_crop_request(args: &Value) -> std::result::Result<Option<CropRequest>, String> {
    let x = opt_number(args, "x")?;
    let y = opt_number(args, "y")?;
    let width = opt_number(args, "width")?;
    let height = opt_number(args, "height")?;
    let center_x = opt_number(args, "center_x")?;
    let center_y = opt_number(args, "center_y")?;
    let size = match args.get("size") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let raw = v
                .as_str()
                .ok_or_else(|| "invalid size: expected 'small', 'medium', or 'large'".to_owned())?;
            Some(ZoomSize::parse_opt(raw).ok_or_else(|| {
                format!("invalid size '{raw}' (expected 'small', 'medium', or 'large')")
            })?)
        }
    };

    let has_rect = x.is_some() || y.is_some() || width.is_some() || height.is_some();
    let has_zoom = center_x.is_some() || center_y.is_some() || size.is_some();
    if has_rect && has_zoom {
        return Err(
            "cannot combine explicit crop (x, y, width, height) with zoom (center_x, center_y, size)"
                .to_owned(),
        );
    }
    if has_rect {
        let (Some(x), Some(y), Some(width), Some(height)) = (x, y, width, height) else {
            return Err("explicit crop requires x, y, width, and height".to_owned());
        };
        if width <= 0.0 || height <= 0.0 {
            return Err("crop width and height must be positive".to_owned());
        }
        return Ok(Some(CropRequest::Rect {
            x,
            y,
            width,
            height,
        }));
    }
    if has_zoom {
        let (Some(center_x), Some(center_y)) = (center_x, center_y) else {
            return Err("zoom requires center_x and center_y".to_owned());
        };
        return Ok(Some(CropRequest::Zoom {
            center_x,
            center_y,
            size: size.unwrap_or(ZoomSize::Medium),
        }));
    }
    Ok(None)
}

pub fn plan_crop(
    request: CropRequest,
    img_w: u32,
    img_h: u32,
) -> std::result::Result<CropPlan, String> {
    if img_w == 0 || img_h == 0 {
        return Err("screenshot has zero dimensions".to_owned());
    }
    let (x, y, width, height) = match request {
        CropRequest::Rect {
            x,
            y,
            width,
            height,
        } => clamp_rect(x, y, width, height, img_w, img_h)?,
        CropRequest::Zoom {
            center_x,
            center_y,
            size,
        } => zoom_rect(center_x, center_y, size, img_w, img_h)?,
    };
    if width < MIN_CROP_DIM || height < MIN_CROP_DIM {
        return Err(format!(
            "crop region {width}x{height} is too small (minimum {MIN_CROP_DIM}x{MIN_CROP_DIM} pixels)"
        ));
    }
    let raw_scale = MAX_UPSCALE
        .min(img_w as f64 / width as f64)
        .min(img_h as f64 / height as f64);
    let scale = if raw_scale < MIN_UPSCALE_STEP {
        1.0
    } else {
        raw_scale
    };
    let out_width = ((width as f64 * scale).round() as u32).clamp(1, img_w);
    let out_height = ((height as f64 * scale).round() as u32).clamp(1, img_h);
    Ok(CropPlan {
        x,
        y,
        width,
        height,
        out_width,
        out_height,
        scale,
    })
}

fn clamp_rect(
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    img_w: u32,
    img_h: u32,
) -> std::result::Result<(u32, u32, u32, u32), String> {
    if ![x, y, width, height].iter().all(|v| v.is_finite()) {
        return Err("crop coordinates must be finite numbers".to_owned());
    }
    if width <= 0.0 || height <= 0.0 {
        return Err("crop width and height must be positive".to_owned());
    }
    let fw = img_w as f64;
    let fh = img_h as f64;
    let x0 = x.clamp(0.0, fw);
    let y0 = y.clamp(0.0, fh);
    let x1 = (x + width).clamp(0.0, fw);
    let y1 = (y + height).clamp(0.0, fh);
    if x1 <= x0 || y1 <= y0 {
        return Err(format!(
            "crop rectangle (x={x}, y={y}, width={width}, height={height}) is outside the {img_w}x{img_h} screenshot"
        ));
    }
    let ix0 = (x0.floor() as u32).min(img_w);
    let iy0 = (y0.floor() as u32).min(img_h);
    let ix1 = (x1.ceil() as u32).min(img_w);
    let iy1 = (y1.ceil() as u32).min(img_h);
    Ok((ix0, iy0, ix1.saturating_sub(ix0), iy1.saturating_sub(iy0)))
}

fn zoom_rect(
    center_x: f64,
    center_y: f64,
    size: ZoomSize,
    img_w: u32,
    img_h: u32,
) -> std::result::Result<(u32, u32, u32, u32), String> {
    if !center_x.is_finite() || !center_y.is_finite() {
        return Err("zoom center must be finite numbers".to_owned());
    }
    if center_x < 0.0 || center_x >= img_w as f64 || center_y < 0.0 || center_y >= img_h as f64 {
        return Err(format!(
            "zoom center ({center_x},{center_y}) is outside the {img_w}x{img_h} screenshot"
        ));
    }
    let div = size.divisor();
    let width = (img_w / div).max(MIN_CROP_DIM).min(img_w);
    let height = (img_h / div).max(MIN_CROP_DIM).min(img_h);
    let max_x = img_w - width;
    let max_y = img_h - height;
    let x = ((center_x - width as f64 / 2.0).round().max(0.0) as u32).min(max_x);
    let y = ((center_y - height as f64 / 2.0).round().max(0.0) as u32).min(max_y);
    Ok((x, y, width, height))
}

pub fn crop_png(png: &[u8], request: CropRequest) -> Result<(Vec<u8>, CropPlan, u32, u32)> {
    let img = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .context("failed to decode screenshot PNG")?;
    let (img_w, img_h) = (img.width(), img.height());
    let plan = plan_crop(request, img_w, img_h).map_err(anyhow::Error::msg)?;
    let cropped =
        image::imageops::crop_imm(&img, plan.x, plan.y, plan.width, plan.height).to_image();
    let output = if plan.out_width == plan.width && plan.out_height == plan.height {
        cropped
    } else {
        image::imageops::resize(
            &cropped,
            plan.out_width,
            plan.out_height,
            image::imageops::FilterType::CatmullRom,
        )
    };
    let mut buf = std::io::Cursor::new(Vec::new());
    output
        .write_to(&mut buf, image::ImageFormat::Png)
        .context("failed to encode cropped screenshot PNG")?;
    Ok((buf.into_inner(), plan, img_w, img_h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn synthetic_png(w: u32, h: u32) -> Vec<u8> {
        let mut img = image::RgbImage::new(w, h);
        for (x, y, px) in img.enumerate_pixels_mut() {
            *px = if x < w / 2 && y < h / 2 {
                image::Rgb([255, 0, 0])
            } else if x >= w / 2 && y < h / 2 {
                image::Rgb([0, 255, 0])
            } else if x < w / 2 {
                image::Rgb([0, 0, 255])
            } else {
                image::Rgb([255, 255, 0])
            };
        }
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn parse_returns_none_without_crop_params_and_rejects_partial_or_mixed() {
        assert_eq!(parse_crop_request(&json!({})).unwrap(), None);
        assert_eq!(
            parse_crop_request(&json!({"serial": "<device-serial>"})).unwrap(),
            None
        );
        assert_eq!(
            parse_crop_request(&json!({"x": null, "size": null})).unwrap(),
            None
        );
        assert_eq!(
            parse_crop_request(&json!({"x": 10, "y": 20, "width": 100, "height": 200})).unwrap(),
            Some(CropRequest::Rect {
                x: 10.0,
                y: 20.0,
                width: 100.0,
                height: 200.0
            })
        );
        assert_eq!(
            parse_crop_request(&json!({"center_x": 540, "center_y": 1200})).unwrap(),
            Some(CropRequest::Zoom {
                center_x: 540.0,
                center_y: 1200.0,
                size: ZoomSize::Medium
            })
        );
        assert_eq!(
            parse_crop_request(&json!({"center_x": 1, "center_y": 2, "size": " SMALL "})).unwrap(),
            Some(CropRequest::Zoom {
                center_x: 1.0,
                center_y: 2.0,
                size: ZoomSize::Small
            })
        );

        for (args, needle) in [
            (json!({"x": 1, "y": 2}), "requires x, y, width, and height"),
            (
                json!({"width": 100, "height": 100}),
                "requires x, y, width, and height",
            ),
            (
                json!({"x": 0, "y": 0, "width": 0, "height": 10}),
                "must be positive",
            ),
            (
                json!({"x": 0, "y": 0, "width": 10, "height": -5}),
                "must be positive",
            ),
            (
                json!({"x": "left", "y": 0, "width": 10, "height": 10}),
                "invalid x",
            ),
            (
                json!({"center_x": 10}),
                "zoom requires center_x and center_y",
            ),
            (
                json!({"size": "small"}),
                "zoom requires center_x and center_y",
            ),
            (
                json!({"center_x": 10, "center_y": 10, "size": "huge"}),
                "invalid size 'huge'",
            ),
            (
                json!({"center_x": 10, "center_y": 10, "size": 3}),
                "invalid size",
            ),
            (
                json!({"x": 0, "y": 0, "width": 10, "height": 10, "center_x": 5}),
                "cannot combine",
            ),
            (
                json!({"x": 0, "y": 0, "width": 10, "height": 10, "size": "small"}),
                "cannot combine",
            ),
        ] {
            let err = parse_crop_request(&args).unwrap_err();
            assert!(err.contains(needle), "args={args} err={err}");
        }
    }

    #[test]
    fn zoom_tiers_use_screen_fractions_and_slide_inside_edges() {
        let (w, h) = (1080, 2400);
        for (size, div) in [
            (ZoomSize::Small, 6),
            (ZoomSize::Medium, 3),
            (ZoomSize::Large, 2),
        ] {
            let center = plan_crop(
                CropRequest::Zoom {
                    center_x: 540.0,
                    center_y: 1200.0,
                    size,
                },
                w,
                h,
            )
            .unwrap();
            assert_eq!((center.width, center.height), (w / div, h / div));
            assert_eq!(center.x + center.width / 2, w / 2);
            assert_eq!(center.y + center.height / 2, h / 2);

            let top_left = plan_crop(
                CropRequest::Zoom {
                    center_x: 0.0,
                    center_y: 0.0,
                    size,
                },
                w,
                h,
            )
            .unwrap();
            assert_eq!((top_left.x, top_left.y), (0, 0));
            assert_eq!((top_left.width, top_left.height), (w / div, h / div));

            let bottom_right = plan_crop(
                CropRequest::Zoom {
                    center_x: (w - 1) as f64,
                    center_y: (h - 1) as f64,
                    size,
                },
                w,
                h,
            )
            .unwrap();
            assert_eq!(bottom_right.x + bottom_right.width, w);
            assert_eq!(bottom_right.y + bottom_right.height, h);
        }
    }

    #[test]
    fn rect_clamps_to_bounds_and_rejects_outside_or_tiny_regions() {
        let (w, h) = (1000, 2000);
        let clamped = plan_crop(
            CropRequest::Rect {
                x: -40.0,
                y: 1960.0,
                width: 140.0,
                height: 200.0,
            },
            w,
            h,
        )
        .unwrap();
        assert_eq!(
            (clamped.x, clamped.y, clamped.width, clamped.height),
            (0, 1960, 100, 40)
        );

        let fractional = plan_crop(
            CropRequest::Rect {
                x: 10.4,
                y: 20.6,
                width: 50.2,
                height: 60.1,
            },
            w,
            h,
        )
        .unwrap();
        assert_eq!(
            (
                fractional.x,
                fractional.y,
                fractional.width,
                fractional.height
            ),
            (10, 20, 51, 61)
        );

        for req in [
            CropRequest::Rect {
                x: 1000.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
            CropRequest::Rect {
                x: -200.0,
                y: 10.0,
                width: 100.0,
                height: 100.0,
            },
            CropRequest::Rect {
                x: 1e308,
                y: 0.0,
                width: 1e308,
                height: 1e308,
            },
            CropRequest::Rect {
                x: f64::NAN,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
            CropRequest::Rect {
                x: 0.0,
                y: 0.0,
                width: -1.0,
                height: 100.0,
            },
        ] {
            assert!(plan_crop(req, w, h).is_err(), "expected error for {req:?}");
        }

        let tiny = plan_crop(
            CropRequest::Rect {
                x: 995.0,
                y: 100.0,
                width: 50.0,
                height: 50.0,
            },
            w,
            h,
        )
        .unwrap_err();
        assert!(tiny.contains("too small"), "{tiny}");

        let outside_zoom = plan_crop(
            CropRequest::Zoom {
                center_x: 1000.0,
                center_y: 500.0,
                size: ZoomSize::Small,
            },
            w,
            h,
        )
        .unwrap_err();
        assert!(outside_zoom.contains("outside"), "{outside_zoom}");

        assert!(plan_crop(
            CropRequest::Zoom {
                center_x: 0.0,
                center_y: 0.0,
                size: ZoomSize::Small
            },
            0,
            100
        )
        .unwrap_err()
        .contains("zero dimensions"));
    }

    #[test]
    fn upscale_is_capped_never_exceeds_full_frame_and_skips_marginal_zoom() {
        let small = plan_crop(
            CropRequest::Rect {
                x: 100.0,
                y: 100.0,
                width: 100.0,
                height: 200.0,
            },
            1080,
            2400,
        )
        .unwrap();
        assert_eq!(small.scale, MAX_UPSCALE);
        assert_eq!((small.out_width, small.out_height), (300, 600));

        let medium = plan_crop(
            CropRequest::Zoom {
                center_x: 540.0,
                center_y: 1200.0,
                size: ZoomSize::Medium,
            },
            1080,
            2400,
        )
        .unwrap();
        assert_eq!(medium.scale, 3.0);
        assert_eq!((medium.out_width, medium.out_height), (1080, 2400));

        let wide_crop = plan_crop(
            CropRequest::Rect {
                x: 0.0,
                y: 0.0,
                width: 720.0,
                height: 400.0,
            },
            1080,
            2400,
        )
        .unwrap();
        assert_eq!(wide_crop.scale, 1.5);
        assert_eq!((wide_crop.out_width, wide_crop.out_height), (1080, 600));

        let nearly_full = plan_crop(
            CropRequest::Rect {
                x: 0.0,
                y: 0.0,
                width: 1000.0,
                height: 2200.0,
            },
            1080,
            2400,
        )
        .unwrap();
        assert_eq!(nearly_full.scale, 1.0);
        assert_eq!(
            (nearly_full.out_width, nearly_full.out_height),
            (1000, 2200)
        );

        for (w, h) in [(720, 1280), (1080, 2400), (1440, 3168), (2560, 1600)] {
            for size in [ZoomSize::Small, ZoomSize::Medium, ZoomSize::Large] {
                let plan = plan_crop(
                    CropRequest::Zoom {
                        center_x: w as f64 * 0.25,
                        center_y: h as f64 * 0.75,
                        size,
                    },
                    w,
                    h,
                )
                .unwrap();
                assert!(plan.scale >= 1.0 && plan.scale <= MAX_UPSCALE);
                assert!(plan.x + plan.width <= w && plan.y + plan.height <= h);
                assert!(plan.out_width <= w && plan.out_height <= h);
                assert_eq!(
                    plan.out_width,
                    (plan.width as f64 * plan.scale).round() as u32
                );
                assert_eq!(
                    plan.out_height,
                    (plan.height as f64 * plan.scale).round() as u32
                );
            }
        }
    }

    #[test]
    fn coordinate_roundtrip_and_mapping_hint_text() {
        let plan = plan_crop(
            CropRequest::Rect {
                x: 180.0,
                y: 400.0,
                width: 180.0,
                height: 400.0,
            },
            1080,
            2400,
        )
        .unwrap();
        assert_eq!(plan.scale, 3.0);
        assert_eq!(plan.to_full_screen(0.0, 0.0), (180.0, 400.0));
        assert_eq!(plan.to_full_screen(270.0, 600.0), (270.0, 600.0));
        assert_eq!(plan.to_full_screen(540.0, 1200.0), (360.0, 800.0));

        let (orig_x, orig_y) = (245.0, 715.0);
        let local_x = (orig_x - plan.x as f64) * plan.scale;
        let local_y = (orig_y - plan.y as f64) * plan.scale;
        let (rx, ry) = plan.to_full_screen(local_x, local_y);
        assert!((rx - orig_x).abs() < 1e-9 && (ry - orig_y).abs() < 1e-9);

        let (tx, ty) = plan.to_tap_space(local_x, local_y, 1080, 2400, 480, 1056);
        assert!((tx - orig_x * 480.0 / 1080.0).abs() < 1e-9);
        assert!((ty - orig_y * 1056.0 / 2400.0).abs() < 1e-9);

        let hint = plan.mapping_hint(1080, 2400, None);
        assert!(hint.contains("crop origin=(180,400)"), "{hint}");
        assert!(hint.contains("scale=3 -> 540x1200"), "{hint}");
        assert!(hint.contains("original_x = 180 + local_x / 3"), "{hint}");
        assert!(hint.contains("original_y = 400 + local_y / 3"), "{hint}");
        assert!(!hint.contains("tap_x ="), "{hint}");

        let hint_stream = plan.mapping_hint(1080, 2400, Some((480, 1056)));
        assert!(
            hint_stream.contains("tap_x = original_x * 480 / 1080"),
            "{hint_stream}"
        );
        assert!(
            hint_stream.contains("tap_y = original_y * 1056 / 2400"),
            "{hint_stream}"
        );

        assert_eq!(format_scale(1.0), "1");
        assert_eq!(format_scale(2.5), "2.5");
        assert_eq!(format_scale(1.44), "1.44");
    }

    #[test]
    fn crop_png_extracts_region_and_upscales_within_cap() {
        let png = synthetic_png(120, 240);
        let (cropped, plan, full_w, full_h) = crop_png(
            &png,
            CropRequest::Rect {
                x: 0.0,
                y: 0.0,
                width: 40.0,
                height: 80.0,
            },
        )
        .unwrap();
        assert_eq!((full_w, full_h), (120, 240));
        assert_eq!(plan.scale, 3.0);
        assert_eq!((plan.out_width, plan.out_height), (120, 240));

        let decoded = image::load_from_memory_with_format(&cropped, image::ImageFormat::Png)
            .unwrap()
            .to_rgb8();
        assert_eq!(decoded.dimensions(), (120, 240));
        assert_eq!(*decoded.get_pixel(10, 10), image::Rgb([255, 0, 0]));
        assert_eq!(*decoded.get_pixel(110, 230), image::Rgb([255, 0, 0]));

        let (zoomed, zplan, _, _) = crop_png(
            &png,
            CropRequest::Zoom {
                center_x: 119.0,
                center_y: 239.0,
                size: ZoomSize::Large,
            },
        )
        .unwrap();
        assert_eq!(
            (zplan.x, zplan.y, zplan.width, zplan.height),
            (60, 120, 60, 120)
        );
        assert_eq!(zplan.scale, 2.0);
        let zdecoded = image::load_from_memory_with_format(&zoomed, image::ImageFormat::Png)
            .unwrap()
            .to_rgb8();
        assert_eq!(zdecoded.dimensions(), (120, 240));
        assert_eq!(*zdecoded.get_pixel(60, 120), image::Rgb([255, 255, 0]));

        assert!(crop_png(
            &png,
            CropRequest::Rect {
                x: 500.0,
                y: 500.0,
                width: 50.0,
                height: 50.0
            }
        )
        .is_err());
        assert!(crop_png(
            b"not-a-png",
            CropRequest::Zoom {
                center_x: 1.0,
                center_y: 1.0,
                size: ZoomSize::Small
            }
        )
        .is_err());
    }
}
