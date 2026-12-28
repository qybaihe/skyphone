use std::time::{Duration, Instant};

use crate::adb::Adb;
use crate::geometry::GeometrySnapshot;
use crate::uiautomator::parse_bounds;

pub const IME_CACHE_TTL: Duration = Duration::from_millis(2500);
pub const IME_FAILURE_TTL: Duration = Duration::from_millis(1000);
pub const IME_PROBE_TIMEOUT: Duration = Duration::from_millis(600);

const PROBE_SCRIPT: &str = concat!(
    "i=$(dumpsys input_method 2>/dev/null | grep -E 'mInputShown=|mImeWindowVis=|mFrame=|mVisibleFrame=|InsetsSource'); ",
    "echo __IMMS__; echo \"$i\"; ",
    "if echo \"$i\" | grep -qE 'mInputShown=true|mImeWindowVis=(0x)?0*[1-9a-fA-F]'; then ",
    "echo __WINDOW__; ",
    "dumpsys window 2>/dev/null | grep -E 'mDisplayFrame=|InsetsSource|Window #|ty=INPUT_METHOD|Frames:|mFrame=|mVisibleFrame=|isVisible=|isVisibleRequested=|isOnScreen='; ",
    "fi"
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImeWindow {
    pub top: u32,
    pub display_height: Option<u32>,
}

#[derive(Debug, Clone)]
struct CacheEntry {
    at: Instant,
    rotation_epoch: u64,
    ttl: Duration,
    window: Option<ImeWindow>,
}

impl CacheEntry {
    fn is_fresh(&self, rotation_epoch: u64, now: Instant) -> bool {
        self.rotation_epoch == rotation_epoch && now.saturating_duration_since(self.at) < self.ttl
    }
}

#[derive(Debug, Clone)]
pub struct ImeProbe {
    adb: Adb,
    serial: String,
    physical: (u32, u32),
    timeout: Duration,
    cache: Option<CacheEntry>,
}

impl ImeProbe {
    pub fn new(adb: Adb, serial: String, physical: (u32, u32)) -> Self {
        Self {
            adb,
            serial,
            physical,
            timeout: IME_PROBE_TIMEOUT,
            cache: None,
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn invalidate(&mut self) {
        self.cache = None;
    }

    pub fn cached_video_top(&self, snap: &GeometrySnapshot) -> Option<u32> {
        cached_video_top_at(&self.cache, snap, self.physical, Instant::now())
    }

    pub async fn refresh(&mut self, snap: &GeometrySnapshot) -> Option<u32> {
        refresh_cache(
            &mut self.cache,
            snap,
            self.physical,
            self.timeout,
            Instant::now,
            self.adb.shell(&self.serial, PROBE_SCRIPT),
        )
        .await
    }
}

fn cached_video_top_at(
    cache: &Option<CacheEntry>,
    snap: &GeometrySnapshot,
    physical: (u32, u32),
    now: Instant,
) -> Option<u32> {
    let entry = cache.as_ref()?;
    if !entry.is_fresh(snap.rotation_epoch, now) {
        return None;
    }
    entry.window.and_then(|w| video_ime_top(w, snap, physical))
}

async fn refresh_cache<Fut>(
    cache: &mut Option<CacheEntry>,
    snap: &GeometrySnapshot,
    physical: (u32, u32),
    timeout: Duration,
    now: impl Fn() -> Instant,
    probe: Fut,
) -> Option<u32>
where
    Fut: std::future::Future<Output = anyhow::Result<String>>,
{
    if let Some(entry) = cache.as_ref() {
        if entry.is_fresh(snap.rotation_epoch, now()) {
            return entry.window.and_then(|w| video_ime_top(w, snap, physical));
        }
    }
    let probed = tokio::time::timeout(timeout, probe).await;
    let (ttl, window) = match probed {
        Ok(Ok(out)) => (IME_CACHE_TTL, parse_ime_probe(&out)),
        Ok(Err(_)) => {
            tracing::debug!("ime probe failed; using unclamped scroll");
            (IME_FAILURE_TTL, None)
        }
        Err(_) => {
            tracing::debug!(
                "ime probe timed out after {}ms; using unclamped scroll",
                timeout.as_millis()
            );
            (IME_FAILURE_TTL, None)
        }
    };
    *cache = Some(CacheEntry {
        at: now(),
        rotation_epoch: snap.rotation_epoch,
        ttl,
        window,
    });
    window.and_then(|w| video_ime_top(w, snap, physical))
}

/// Maps a physical-pixel IME top edge into video-frame pixels, inferring the
/// rotated display height from `physical` when the dump omits it.
pub fn video_ime_top(ime: ImeWindow, snap: &GeometrySnapshot, physical: (u32, u32)) -> Option<u32> {
    let display_h = ime.display_height.filter(|&h| h > 0).unwrap_or_else(|| {
        if snap.video_w > snap.video_h {
            physical.0.min(physical.1)
        } else {
            physical.0.max(physical.1)
        }
    });
    if display_h == 0 {
        return None;
    }
    let scaled = (ime.top as f64 * snap.video_h as f64 / display_h as f64).round();
    Some(scaled.clamp(0.0, snap.video_h as f64) as u32)
}

/// Parses `dumpsys input_method` visibility flags. `mImeWindowVis` (Android 11+)
/// takes precedence over `mInputShown` (Android <= 10 and OEM builds).
pub fn parse_imms_visibility(dump: &str) -> Option<bool> {
    let mut shown: Option<bool> = None;
    for line in dump.lines() {
        for token in line.split_whitespace() {
            if let Some(v) = token.strip_prefix("mImeWindowVis=") {
                if let Some(bits) = parse_int(v) {
                    return Some(bits != 0);
                }
            } else if let Some(v) = token.strip_prefix("mInputShown=") {
                match v.trim_end_matches(',') {
                    "true" => shown = Some(true),
                    "false" => shown = shown.or(Some(false)),
                    _ => {}
                }
            }
        }
    }
    shown
}

/// Parses the sectioned probe output (`__IMMS__` / `__WINDOW__`) or a raw
/// `dumpsys window` snippet. Returns `None` when the IME is hidden or unknown.
pub fn parse_ime_probe(output: &str) -> Option<ImeWindow> {
    let normalized = output.replace("\r\n", "\n");
    if !normalized.contains("__IMMS__") {
        return parse_ime_window_dump(&normalized);
    }
    let sections = split_sections(&normalized);
    let section = |name: &str| {
        sections
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
            .unwrap_or("")
    };
    let imms = section("__IMMS__");
    if parse_imms_visibility(imms) == Some(false) {
        return None;
    }
    parse_ime_window_dump(imms).or_else(|| parse_ime_window_dump(section("__WINDOW__")))
}

/// Finds the visible IME top edge in `dumpsys window` output from an `ime`
/// `InsetsSource` (Android 11+) or the `InputMethod` window frame.
pub fn parse_ime_window_dump(dump: &str) -> Option<ImeWindow> {
    let mut display_height: Option<u32> = None;
    let mut insets_top: Option<u32> = None;
    let mut in_ime_window = false;
    let mut win_visible: Option<bool> = None;
    let mut win_requested: Option<bool> = None;
    let mut win_on_screen: Option<bool> = None;
    let mut win_frame: Option<[i32; 4]> = None;
    let mut win_display_h: Option<u32> = None;
    let mut window_result: Option<ImeWindow> = None;

    for raw in dump.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("Window #") && line.contains("Window{") {
            record_window(
                in_ime_window,
                win_visible.or(win_requested).or(win_on_screen),
                win_frame,
                win_display_h.or(display_height),
                &mut window_result,
            );
            in_ime_window = is_ime_window_header(line);
            win_visible = None;
            win_requested = None;
            win_on_screen = None;
            win_frame = None;
            win_display_h = None;
            continue;
        }
        if let Some(rect) = extract_value(line, "mDisplayFrame=").and_then(parse_rect) {
            let h = rect[3] - rect[1];
            if h > 0 {
                display_height = Some(h as u32);
            }
        }
        if line.contains("InsetsSource") {
            if let Some(top) = parse_insets_source_top(line) {
                insets_top = Some(insets_top.map_or(top, |t| t.min(top)));
            }
        }
        if line.contains("ty=INPUT_METHOD") {
            in_ime_window = true;
        }
        if in_ime_window {
            if line.starts_with("Frames:") {
                if let Some(r) = extract_value(line, "frame=").and_then(parse_rect) {
                    win_frame = Some(r);
                }
                if let Some(r) = extract_value(line, "display=").and_then(parse_rect) {
                    let h = r[3] - r[1];
                    if h > 0 {
                        win_display_h = Some(h as u32);
                    }
                }
            } else if let Some(r) = extract_value(line, "mFrame=").and_then(parse_rect) {
                win_frame = Some(r);
            }
            for token in line.split_whitespace() {
                match token {
                    "isVisible=true" => win_visible = Some(true),
                    "isVisible=false" => win_visible = Some(false),
                    "isVisibleRequested=true" => win_requested = Some(true),
                    "isVisibleRequested=false" => win_requested = Some(false),
                    "isOnScreen=true" => win_on_screen = Some(true),
                    "isOnScreen=false" => win_on_screen = Some(false),
                    _ => {}
                }
            }
        }
    }
    record_window(
        in_ime_window,
        win_visible.or(win_requested).or(win_on_screen),
        win_frame,
        win_display_h.or(display_height),
        &mut window_result,
    );

    if let Some(top) = insets_top {
        return Some(ImeWindow {
            top,
            display_height,
        });
    }
    window_result
}

fn record_window(
    in_ime_window: bool,
    visible: Option<bool>,
    frame: Option<[i32; 4]>,
    display_height: Option<u32>,
    out: &mut Option<ImeWindow>,
) {
    if !in_ime_window || visible != Some(true) {
        return;
    }
    let Some(rect) = frame else { return };
    let Ok(top) = u32::try_from(rect[1]) else {
        return;
    };
    match out {
        Some(existing) if existing.top <= top => {}
        _ => {
            *out = Some(ImeWindow {
                top,
                display_height,
            });
        }
    }
}

fn is_ime_window_header(line: &str) -> bool {
    let Some(start) = line.find("Window{") else {
        return false;
    };
    let rest = &line[start + "Window{".len()..];
    let Some(end) = rest.find('}') else {
        return false;
    };
    rest[..end]
        .split_whitespace()
        .next_back()
        .is_some_and(|title| title == "InputMethod")
}

fn parse_insets_source_top(line: &str) -> Option<u32> {
    let ty = extract_value(line, "mType=")?;
    if !matches!(ty.to_ascii_lowercase().as_str(), "ime" | "itype_ime" | "19") {
        return None;
    }
    if extract_value(line, "mVisible=") != Some("true") {
        return None;
    }
    let rect = extract_value(line, "mVisibleFrame=")
        .and_then(parse_rect)
        .or_else(|| extract_value(line, "mFrame=").and_then(parse_rect))?;
    u32::try_from(rect[1]).ok()
}

fn split_sections(output: &str) -> Vec<(String, String)> {
    let mut sections: Vec<(String, String)> = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("__") && trimmed.ends_with("__") && trimmed.len() > 4 {
            sections.push((trimmed.to_owned(), String::new()));
        } else if let Some((_, body)) = sections.last_mut() {
            if !body.is_empty() {
                body.push('\n');
            }
            body.push_str(line);
        }
    }
    sections
}

fn parse_int(raw: &str) -> Option<u32> {
    let s = raw.trim().trim_end_matches(',');
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u32>().ok()
    }
}

fn extract_value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let bytes = line.as_bytes();
    let mut start = 0;
    while let Some(rel) = line[start..].find(key) {
        let pos = start + rel;
        let at_boundary =
            pos == 0 || bytes[pos - 1].is_ascii_whitespace() || bytes[pos - 1] == b'{';
        if at_boundary {
            let rest = &line[pos + key.len()..];
            if let Some(inner) = rest.strip_prefix("Rect(") {
                let close = inner.find(')')?;
                return Some(&rest[.."Rect(".len() + close + 1]);
            }
            let end = rest
                .find(|c: char| c.is_whitespace() || c == '}')
                .unwrap_or(rest.len());
            return Some(&rest[..end]);
        }
        start = pos + key.len();
    }
    None
}

fn parse_rect(raw: &str) -> Option<[i32; 4]> {
    let s = raw.trim().trim_end_matches(',');
    if let Some(inner) = s.strip_prefix("Rect(").and_then(|r| r.strip_suffix(')')) {
        let (left, right) = inner.split_once('-')?;
        let (l, t) = left.split_once(',')?;
        let (r, b) = right.split_once(',')?;
        let rect = [
            l.trim().parse().ok()?,
            t.trim().parse().ok()?,
            r.trim().parse().ok()?,
            b.trim().parse().ok()?,
        ];
        return (rect[2] > rect[0] && rect[3] > rect[1]).then_some(rect);
    }
    parse_bounds(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AOSP_PROBE_VISIBLE: &str = r#"__IMMS__
  mShowRequested=false mShowExplicitlyRequested=false mShowForced=false mImeWindowVis=3
__WINDOW__
  InsetsState
    mDisplayFrame=Rect(0, 0 - 1440, 3168)
    mDisplayCutout=DisplayCutout{insets=Rect(0, 120 - 0, 0)}
    InsetsSource: {3 mType=statusBars mFrame=[0,0][1440,120] mVisible=true mFlags= mSideHint=TOP}
    InsetsSource: {d63b0002 mType=ime mFrame=[0,2000][1440,3168] mVisibleFrame=[0,2000][1440,3168] mVisible=true mFlags= mSideHint=BOTTOM}
  Window #9 Window{a1b2c3d u0 InputMethod}:
    mAttrs={(0,0)(fillxwrap) gr=BOTTOM CENTER_VERTICAL sim={adjust=resize} ty=INPUT_METHOD fmt=TRANSPARENT}
    Frames: parent=[0,0][1440,3168] display=[0,0][1440,3168] frame=[0,2000][1440,3168] last=[0,2000][1440,3168] insetsChanged=false
    isVisible=true
    isOnScreen=true
  Window #10 Window{e4f5a6b u0 com.tencent.mm/com.tencent.mm.ui.LauncherUI}:
    Frames: parent=[0,0][1440,3168] display=[0,0][1440,3168] frame=[0,0][1440,3168] last=[0,0][1440,3168] insetsChanged=false
    isVisible=true
"#;

    const AOSP_PROBE_HIDDEN: &str = r#"__IMMS__
  mShowRequested=false mShowExplicitlyRequested=false mShowForced=false mImeWindowVis=0
"#;

    const COLOROS_WINDOW_DUMP: &str = r#"  Window #6 Window{77aa88b u0 com.sohu.inputmethod.sogouoem}:
    mAttrs={(0,0)(fillxwrap) gr=BOTTOM ty=APPLICATION fmt=TRANSPARENT}
    Frames: parent=[0,0][1080,2400] display=[0,0][1080,2400] frame=[0,0][1080,2400] last=[0,0][1080,2400] insetsChanged=false
    isVisible=true
  Window #7 Window{99bb00c u0 InputMethod}:
    mOwnerUid=10234 package=com.sohu.inputmethod.sogouoem
    mAttrs={(0,0)(fillxwrap) gr=BOTTOM CENTER_VERTICAL sim={adjust=pan forwardNavigation} ty=INPUT_METHOD fmt=TRANSPARENT wanim=0x1030056}
    mFrame=[0,1520][1080,2400] last=[0,1520][1080,2400] insetsChanged=false
    isVisible=true mRelayoutCalled=true
    isOnScreen=true
  Window #8 Window{11cc22d u0 com.xingin.xhs/com.xingin.xhs.main.MainActivity}:
    mFrame=[0,0][1080,2400] last=[0,0][1080,2400] insetsChanged=false
    isVisible=true
"#;

    const MIUI_WINDOW_DUMP: &str = r#"  Window #4 Window{abcdef0 u0 InputMethod}:
    mAttrs={(0,0)(fillxwrap) gr=BOTTOM sim={adjust=resize} ty=INPUT_METHOD}
    Frames: parent=[0,0][1080,2400] display=[0,0][1080,2400] frame=[0,1460][1080,2400] last=[0,0][0,0] insetsChanged=false
    isVisibleRequested=true
    isOnScreen=true
"#;

    #[test]
    fn parses_aosp_insets_source_and_display_frame() {
        let ime = parse_ime_probe(AOSP_PROBE_VISIBLE).unwrap();
        assert_eq!(
            ime,
            ImeWindow {
                top: 2000,
                display_height: Some(3168)
            }
        );
        let snap = GeometrySnapshot::passthrough(480, 1056);
        assert_eq!(video_ime_top(ime, &snap, (1440, 3168)), Some(667));
    }

    #[test]
    fn hidden_ime_returns_none() {
        assert_eq!(parse_imms_visibility(AOSP_PROBE_HIDDEN), Some(false));
        assert_eq!(parse_ime_probe(AOSP_PROBE_HIDDEN), None);

        let hidden_window = r#"  Window #7 Window{99bb00c u0 InputMethod}:
    mAttrs={(0,0)(fillxwrap) gr=BOTTOM ty=INPUT_METHOD}
    mFrame=[0,1520][1080,2400] last=[0,1520][1080,2400] insetsChanged=false
    isVisible=false
    isOnScreen=false
"#;
        assert_eq!(parse_ime_window_dump(hidden_window), None);

        let hidden_insets = "InsetsSource: {d63b0002 mType=ime mFrame=[0,2000][1440,3168] mVisibleFrame=null mVisible=false mFlags= mSideHint=BOTTOM}";
        assert_eq!(parse_ime_window_dump(hidden_insets), None);
    }

    #[test]
    fn parses_imms_visibility_variants() {
        assert_eq!(parse_imms_visibility("  mInputShown=true"), Some(true));
        assert_eq!(parse_imms_visibility("  mInputShown=false"), Some(false));
        assert_eq!(parse_imms_visibility("  mImeWindowVis=0x3"), Some(true));
        assert_eq!(parse_imms_visibility("  mImeWindowVis=0x0"), Some(false));
        assert_eq!(
            parse_imms_visibility("  mInputShown=false mImeWindowVis=1"),
            Some(true)
        );
        assert_eq!(parse_imms_visibility("  mImeWindowVis=abc"), None);
        assert_eq!(parse_imms_visibility(""), None);
    }

    #[test]
    fn parses_coloros_legacy_mframe_and_miui_frames_lines() {
        let coloros = parse_ime_window_dump(COLOROS_WINDOW_DUMP).unwrap();
        assert_eq!(coloros.top, 1520);
        assert_eq!(coloros.display_height, None);
        let snap = GeometrySnapshot::passthrough(480, 1056);
        assert_eq!(video_ime_top(coloros, &snap, (1080, 2400)), Some(669));

        let miui = parse_ime_window_dump(MIUI_WINDOW_DUMP).unwrap();
        assert_eq!(
            miui,
            ImeWindow {
                top: 1460,
                display_height: Some(2400)
            }
        );
    }

    #[test]
    fn parses_rect_format_and_falls_back_to_mframe_when_visible_frame_null() {
        let dump = "InsetsSource: {d63b0002 mType=ITYPE_IME mFrame=Rect(0, 900 - 2400, 1440) mVisibleFrame=null mVisible=true mSideHint=BOTTOM}";
        let ime = parse_ime_window_dump(dump).unwrap();
        assert_eq!(ime.top, 900);
        assert_eq!(ime.display_height, None);
    }

    #[test]
    fn ignores_unscoped_frame_lines_without_ime_window_or_insets_source() {
        let probe = "__IMMS__\n  mInputShown=true\n  mVisibleFrame=[0,1500][1080,2400]\n";
        assert_eq!(parse_ime_probe(probe), None);
    }

    #[test]
    fn malformed_or_missing_fields_fall_back_safely() {
        for bad in [
            "",
            "Can't find service: input_method",
            "__IMMS__\n",
            "__IMMS__\n  mImeWindowVis=3\n__WINDOW__\n  Window #1 Window{a u0 InputMethod}:\n    Frames: parent=[0,0][1080,2400]\n    isVisible=true\n",
            "InsetsSource: {1 mType=ime mFrame=[0,2400][1080,2400] mVisible=true}",
            "InsetsSource: {1 mType=ime mFrame=broken mVisible=true}",
            "InsetsSource: {1 mType=navigationBars mFrame=[0,2280][1080,2400] mVisible=true}",
        ] {
            assert_eq!(parse_ime_probe(bad), None, "input: {bad:?}");
        }
    }

    #[test]
    fn maps_landscape_and_small_screen_edges() {
        let landscape_snap = GeometrySnapshot::passthrough(1056, 480);
        let ime = ImeWindow {
            top: 900,
            display_height: None,
        };
        assert_eq!(video_ime_top(ime, &landscape_snap, (1440, 3168)), Some(300));

        let explicit = ImeWindow {
            top: 900,
            display_height: Some(1600),
        };
        assert_eq!(
            video_ime_top(explicit, &landscape_snap, (2560, 1600)),
            Some(270)
        );

        let full_cover = ImeWindow {
            top: 0,
            display_height: Some(2400),
        };
        let portrait = GeometrySnapshot::passthrough(480, 1056);
        assert_eq!(video_ime_top(full_cover, &portrait, (1080, 2400)), Some(0));

        let below_screen = ImeWindow {
            top: 2500,
            display_height: Some(2400),
        };
        assert_eq!(
            video_ime_top(below_screen, &portrait, (1080, 2400)),
            Some(1056)
        );

        assert_eq!(
            video_ime_top(
                ImeWindow {
                    top: 100,
                    display_height: None
                },
                &portrait,
                (0, 0)
            ),
            None
        );
    }

    #[tokio::test]
    async fn probe_caches_within_ttl_invalidates_and_falls_back_on_failure() {
        use std::cell::Cell;

        const VISIBLE: &str = "__IMMS__\n  mImeWindowVis=3\n__WINDOW__\n  InsetsSource: {1 mType=ime mFrame=[0,2000][1440,3168] mVisible=true}\n";
        const HIDDEN: &str = "__IMMS__\n  mImeWindowVis=0\n";

        let t0 = Instant::now();
        let clock = Cell::new(t0);
        let now = || clock.get();
        let mut probe = ImeProbe::new(
            Adb::new("unused-adb".into()),
            "<device-serial>".to_owned(),
            (1440, 3168),
        );
        let snap = GeometrySnapshot::new(480, 1056, 480, 1056, 1);
        let calls = Cell::new(0u32);
        macro_rules! refresh {
            ($snap:expr, $result:expr) => {
                refresh_cache(
                    &mut probe.cache,
                    $snap,
                    probe.physical,
                    IME_PROBE_TIMEOUT,
                    now,
                    async {
                        calls.set(calls.get() + 1);
                        $result
                    },
                )
                .await
            };
        }

        assert_eq!(
            cached_video_top_at(&probe.cache, &snap, probe.physical, now()),
            None
        );
        assert_eq!(refresh!(&snap, Ok(VISIBLE.to_owned())), Some(667));
        assert_eq!(calls.get(), 1);
        assert_eq!(
            cached_video_top_at(&probe.cache, &snap, probe.physical, now()),
            Some(667)
        );

        clock.set(t0 + IME_CACHE_TTL - Duration::from_millis(1));
        assert_eq!(
            cached_video_top_at(&probe.cache, &snap, probe.physical, now()),
            Some(667)
        );
        assert_eq!(refresh!(&snap, Ok(VISIBLE.to_owned())), Some(667));
        assert_eq!(calls.get(), 1, "fresh cache must not re-run adb");

        clock.set(t0 + IME_CACHE_TTL);
        assert_eq!(
            cached_video_top_at(&probe.cache, &snap, probe.physical, now()),
            None
        );
        assert_eq!(refresh!(&snap, Ok(HIDDEN.to_owned())), None);
        assert_eq!(calls.get(), 2, "expired cache must re-probe");
        assert_eq!(
            cached_video_top_at(&probe.cache, &snap, probe.physical, now()),
            None
        );

        probe.invalidate();
        assert_eq!(
            cached_video_top_at(&probe.cache, &snap, probe.physical, now()),
            None
        );
        assert_eq!(refresh!(&snap, Ok(VISIBLE.to_owned())), Some(667));
        assert_eq!(calls.get(), 3, "invalidate must force re-probe");

        let rotated = GeometrySnapshot::new(1056, 480, 1056, 480, 2);
        assert_eq!(
            refresh!(&rotated, Err(anyhow::anyhow!("adb shell failed"))),
            None
        );
        assert_eq!(calls.get(), 4, "rotation change must re-probe");

        clock.set(clock.get() + IME_FAILURE_TTL - Duration::from_millis(1));
        assert_eq!(refresh!(&rotated, Ok(VISIBLE.to_owned())), None);
        assert_eq!(
            calls.get(),
            4,
            "failure is cached briefly to avoid repeated stalls"
        );

        clock.set(clock.get() + Duration::from_millis(1));
        assert_eq!(refresh!(&rotated, Ok(VISIBLE.to_owned())), Some(480));
        assert_eq!(calls.get(), 5, "expired failure cache must retry");
    }

    #[tokio::test]
    async fn probe_timeout_caches_failure_for_failure_ttl() {
        use std::cell::Cell;

        let t0 = Instant::now();
        let clock = Cell::new(t0);
        let probe = ImeProbe::new(
            Adb::new("unused-adb".into()),
            "<device-serial>".to_owned(),
            (1440, 3168),
        );
        let snap = GeometrySnapshot::new(480, 1056, 480, 1056, 1);
        let calls = Cell::new(0u32);
        let mut cache = None;

        let res = refresh_cache(
            &mut cache,
            &snap,
            probe.physical,
            Duration::from_millis(20),
            || clock.get(),
            async {
                calls.set(calls.get() + 1);
                std::future::pending::<anyhow::Result<String>>().await
            },
        )
        .await;
        assert_eq!(res, None);
        assert_eq!(calls.get(), 1);
        let entry = cache.as_ref().expect("timeout must cache failure");
        assert_eq!(entry.ttl, IME_FAILURE_TTL);
        assert_eq!(entry.window, None);
        assert_eq!(
            cached_video_top_at(&cache, &snap, probe.physical, clock.get()),
            None
        );
    }
}
