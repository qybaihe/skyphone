use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::adb::Adb;
use crate::apps::{app_name_for_package, app_package_candidates};

const FLAG_ONGOING_EVENT: u32 = 0x0000_0002;
const FLAG_NO_CLEAR: u32 = 0x0000_0020;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationItem {
    pub key: String,
    pub package: String,
    pub app_name: Option<String>,
    pub title: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub big_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_text: Option<String>,
    pub post_time_ms: i64,
    pub ongoing: bool,
    pub clearable: bool,
    pub id: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

#[derive(Default)]
struct RecordBuilder {
    package: String,
    key: String,
    id: Option<i32>,
    tag: Option<String>,
    channel: Option<String>,
    category: Option<String>,
    post_time_ms: Option<i64>,
    flags: Option<u32>,
    ticker_text: Option<String>,
    extras: Vec<(String, String)>,
}

/// Parses `dumpsys notification [--noredact]` output into structured active notifications,
/// sorted newest-first by `post_time_ms`.
pub fn parse_dumpsys_notifications(raw: &str) -> Vec<NotificationItem> {
    let normalized = raw.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.lines().collect();
    let blocks = collect_record_blocks(&lines);
    let mut items: Vec<NotificationItem> = blocks
        .iter()
        .filter_map(|blk| parse_record_block(blk))
        .collect();
    items.sort_by_key(|n| std::cmp::Reverse(n.post_time_ms));
    items
}

/// Filters parsed notifications by ongoing state and optional package/alias query.
pub fn filter_notifications(
    items: Vec<NotificationItem>,
    include_ongoing: bool,
    package: Option<&str>,
    brand: &str,
) -> Vec<NotificationItem> {
    let candidates = package
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(|q| app_package_candidates(q, brand));
    items
        .into_iter()
        .filter(|n| include_ongoing || !n.ongoing)
        .filter(|n| {
            candidates
                .as_ref()
                .is_none_or(|cands| cands.iter().any(|p| p == &n.package))
        })
        .collect()
}

/// Reads active notifications from the device via `dumpsys notification --noredact`,
/// falling back to `dumpsys notification` when `--noredact` is unsupported.
/// Notification contents are never logged.
pub async fn read_notifications(
    adb: &Adb,
    serial: &str,
    include_ongoing: bool,
    package: Option<&str>,
) -> Result<Vec<NotificationItem>> {
    let raw = match adb.shell(serial, "dumpsys notification --noredact").await {
        Ok(out) if !is_unsupported_noredact(&out) => out,
        Ok(_) | Err(_) => adb
            .shell(serial, "dumpsys notification")
            .await
            .context("dumpsys notification failed")?,
    };
    let brand = if package.is_some_and(|p| !p.trim().is_empty()) {
        adb.shell(serial, "getprop ro.product.brand")
            .await
            .unwrap_or_default()
    } else {
        String::new()
    };
    let items = parse_dumpsys_notifications(&raw);
    Ok(filter_notifications(
        items,
        include_ongoing,
        package,
        brand.trim(),
    ))
}

pub fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn format_utc_timestamp(epoch_ms: i64) -> String {
    if epoch_ms <= 0 {
        return "unknown".to_owned();
    }
    let secs = epoch_ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = tod / 3600;
    let min = (tod % 3600) / 60;
    let sec = tod % 60;
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{min:02}:{sec:02}Z")
}

pub fn format_relative_time(post_time_ms: i64, now_ms: i64) -> String {
    if post_time_ms <= 0 {
        return "unknown".to_owned();
    }
    let diff_s = (now_ms - post_time_ms).max(0) / 1000;
    if diff_s < 60 {
        format!("{diff_s}s ago")
    } else if diff_s < 3600 {
        format!("{}m ago", diff_s / 60)
    } else if diff_s < 86_400 {
        format!("{}h ago", diff_s / 3600)
    } else {
        format!("{}d ago", diff_s / 86_400)
    }
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

fn is_unsupported_noredact(out: &str) -> bool {
    let lower = out.to_ascii_lowercase();
    lower.contains("unknown argument")
        || lower.contains("unknown option")
        || lower.contains("unrecognized option")
        || lower.contains("invalid option")
}

fn leading_spaces(line: &str) -> usize {
    line.bytes()
        .take_while(|b| *b == b' ' || *b == b'\t')
        .count()
}

fn is_ascii_section_header(trimmed: &str) -> bool {
    trimmed.is_ascii()
        && !trimmed.contains('=')
        && (trimmed.ends_with(':')
            || trimmed.starts_with("Usage Stats")
            || trimmed.starts_with("Notification History")
            || trimmed.starts_with("Historical notifications")
            || trimmed.starts_with("Snoozed")
            || trimmed.starts_with("mSnoozeHelpers")
            || trimmed.starts_with("Zen Mode")
            || trimmed.starts_with("Ranking")
            || trimmed.starts_with("mRankingHelper"))
}

fn collect_record_blocks<'a>(lines: &[&'a str]) -> Vec<Vec<&'a str>> {
    let mut blocks = Vec::new();
    let mut current: Option<(usize, Vec<&'a str>)> = None;

    if let Some(start_idx) = lines.iter().position(|l| l.trim() == "Notification List:") {
        let list_indent = leading_spaces(lines[start_idx]);
        let mut in_extras = false;
        for &line in &lines[start_idx + 1..] {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                if let Some((_, blk)) = current.as_mut() {
                    blk.push(line);
                }
                continue;
            }
            let indent = leading_spaces(line);
            if indent <= list_indent
                && !trimmed.starts_with("NotificationRecord(")
                && (!in_extras || is_ascii_section_header(trimmed))
            {
                break;
            }
            if trimmed.starts_with("NotificationRecord(")
                && current.as_ref().is_none_or(|(ri, _)| indent <= *ri)
            {
                if let Some((_, blk)) = current.take() {
                    blocks.push(blk);
                }
                current = Some((indent, vec![line]));
                in_extras = false;
            } else if let Some((_, blk)) = current.as_mut() {
                if trimmed.starts_with("extras=") {
                    in_extras = trimmed.ends_with('{')
                        || (trimmed.contains('{') && !trimmed.ends_with('}'));
                } else if in_extras && (trimmed == "}" || trimmed == "})" || trimmed == "},") {
                    in_extras = false;
                }
                blk.push(line);
            }
        }
    } else {
        let mut in_history = false;
        for &line in lines {
            let trimmed = line.trim();
            if trimmed.starts_with("Notification History:")
                || trimmed.starts_with("Historical notifications")
                || trimmed.starts_with("Snoozed")
                || trimmed.starts_with("mSnoozeHelpers")
            {
                in_history = true;
                continue;
            }
            if trimmed == "Notification List:" || trimmed == "Current Notification Manager state:" {
                in_history = false;
                continue;
            }
            if in_history {
                continue;
            }
            if trimmed.starts_with("NotificationRecord(") {
                let indent = leading_spaces(line);
                if current.as_ref().is_none_or(|(ri, _)| indent <= *ri) {
                    if let Some((_, blk)) = current.take() {
                        blocks.push(blk);
                    }
                    current = Some((indent, vec![line]));
                    continue;
                }
            }
            if let Some((_, blk)) = current.as_mut() {
                blk.push(line);
            }
        }
    }

    if let Some((_, blk)) = current.take() {
        blocks.push(blk);
    }
    blocks
}

fn parse_record_block(lines: &[&str]) -> Option<NotificationItem> {
    let (&header, body) = lines.split_first()?;
    let mut b = RecordBuilder::default();
    parse_header_fields(header, &mut b);

    let mut in_extras = false;
    let mut extras_indent = 0usize;
    let mut key_indent: Option<usize> = None;
    let mut bundle_buf: Option<String> = None;

    for &raw_line in body {
        let indent = leading_spaces(raw_line);
        let trimmed = raw_line.trim();

        if let Some(buf) = bundle_buf.as_mut() {
            if !buf.is_empty() {
                buf.push('\n');
            }
            buf.push_str(trimmed);
            if trimmed.ends_with("}]") || trimmed.ends_with('}') {
                let finished = bundle_buf.take().unwrap_or_default();
                b.extras.extend(parse_inline_bundle(&finished));
                in_extras = false;
                key_indent = None;
            }
            continue;
        }

        if in_extras {
            if trimmed == "}" || trimmed == "})" || trimmed == "}," {
                in_extras = false;
                key_indent = None;
                continue;
            }
            if indent <= extras_indent && is_record_field_line(trimmed) {
                in_extras = false;
                key_indent = None;
            } else {
                if key_indent.is_none()
                    && (trimmed.starts_with("Bundle[{") || trimmed.starts_with('{'))
                {
                    let closed = trimmed.ends_with("}]")
                        || (trimmed.starts_with('{')
                            && trimmed.ends_with('}')
                            && trimmed.len() > 1);
                    if closed {
                        b.extras.extend(parse_inline_bundle(trimmed));
                        in_extras = false;
                    } else {
                        bundle_buf = Some(trimmed.to_owned());
                    }
                    continue;
                }
                let is_new_key = key_indent.is_none_or(|ki| indent == ki)
                    && trimmed
                        .split_once('=')
                        .is_some_and(|(k, _)| is_extras_key(k.trim()));
                if is_new_key {
                    if key_indent.is_none() {
                        key_indent = Some(indent);
                    }
                    if let Some((k, v)) = trimmed.split_once('=') {
                        b.extras.push((k.trim().to_owned(), v.to_owned()));
                    }
                } else if trimmed.is_empty() {
                    if let Some((_, last_val)) = b.extras.last_mut() {
                        last_val.push('\n');
                    }
                } else if let Some((_, last_val)) = b.extras.last_mut() {
                    if !last_val.is_empty() {
                        last_val.push('\n');
                    }
                    last_val.push_str(trimmed);
                }
                continue;
            }
        }

        if let Some(rest) = trimmed.strip_prefix("extras=") {
            let rest = rest.trim();
            if rest == "{" {
                in_extras = true;
                extras_indent = indent;
                key_indent = None;
            } else if rest.starts_with('{') || rest.starts_with("Bundle[{") {
                if rest.ends_with('}') || rest.ends_with("}]") {
                    b.extras.extend(parse_inline_bundle(rest));
                } else {
                    in_extras = true;
                    extras_indent = indent;
                    bundle_buf = Some(rest.to_owned());
                }
            }
            continue;
        }

        parse_body_field(trimmed, &mut b);
    }

    if let Some(buf) = bundle_buf.take() {
        b.extras.extend(parse_inline_bundle(&buf));
    }

    finalize_record(b)
}

fn parse_header_fields(header: &str, b: &mut RecordBuilder) {
    if let Some(pkg) = extract_token(header, "pkg=", &[' ', '\t', ')', ':', ',']) {
        b.package = pkg.to_owned();
    }
    if let Some(id) = extract_token(header, "id=", &[' ', '\t', ')', ':', ',']) {
        b.id = id.parse::<i32>().ok();
    }
    if let Some(tag) = extract_token(header, "tag=", &[' ', '\t', ')', ':', ',']) {
        b.tag = non_null_str(tag);
    }
    if let Some(key) = extract_token(header, "key=", &[' ', '\t', ')']) {
        b.key = key.trim_end_matches(':').to_owned();
    }
    if let Some(ch) = extract_token(header, "channel=", &[' ', '\t', ')', ',', ':']) {
        b.channel = non_null_str(ch);
    }
    if let Some(cat) = extract_token(header, "category=", &[' ', '\t', ')', ',', ':']) {
        b.category = non_null_str(cat);
    }
    if let Some(flags) =
        extract_token(header, "flags=", &[' ', '\t', ')', ',', ':']).and_then(parse_flags)
    {
        b.flags = Some(flags);
    }
}

fn parse_body_field(trimmed: &str, b: &mut RecordBuilder) {
    if let Some(v) = trimmed.strip_prefix("pkg=") {
        if b.package.is_empty() {
            b.package = first_word(v).to_owned();
        }
    } else if let Some(v) = trimmed.strip_prefix("opPkg=") {
        if b.package.is_empty() {
            b.package = first_word(v).to_owned();
        }
    } else if let Some(v) = trimmed.strip_prefix("id=") {
        if b.id.is_none() {
            b.id = first_word(v).parse::<i32>().ok();
        }
    } else if let Some(v) = trimmed.strip_prefix("tag=") {
        if b.tag.is_none() {
            b.tag = non_null_str(first_word(v));
        }
    } else if let Some(v) = trimmed.strip_prefix("key=") {
        let k = first_word(v).trim_end_matches(':');
        if !k.is_empty() && k != "null" {
            b.key = k.to_owned();
        }
    } else if let Some(v) = trimmed
        .strip_prefix("channel=")
        .or_else(|| trimmed.strip_prefix("mChannel="))
    {
        if b.channel.is_none() {
            b.channel = non_null_str(first_word(v));
        }
    } else if let Some(v) = trimmed
        .strip_prefix("category=")
        .or_else(|| trimmed.strip_prefix("mCategory="))
    {
        if b.category.is_none() {
            b.category = non_null_str(first_word(v));
        }
    } else if let Some(v) = trimmed.strip_prefix("flags=") {
        if let Some(f) = parse_flags(first_word(v)) {
            b.flags = Some(f);
        }
    } else if let Some(v) = trimmed
        .strip_prefix("when=")
        .or_else(|| trimmed.strip_prefix("postTime="))
        .or_else(|| trimmed.strip_prefix("mPostTime="))
    {
        if b.post_time_ms.is_none() {
            b.post_time_ms = parse_leading_i64(v);
        }
    } else if let Some(v) = trimmed.strip_prefix("tickerText=") {
        if b.ticker_text.is_none() {
            b.ticker_text = non_null_str(v.trim());
        }
    }
}

fn finalize_record(mut b: RecordBuilder) -> Option<NotificationItem> {
    if !b.key.is_empty() {
        let mut parts = b.key.split('|');
        let _user = parts.next();
        if let Some(pkg) = parts.next() {
            if b.package.is_empty() && !pkg.is_empty() {
                b.package = pkg.to_owned();
            }
        }
        if let Some(id_str) = parts.next() {
            if b.id.is_none() {
                b.id = id_str.parse::<i32>().ok();
            }
        }
        if let Some(tag_str) = parts.next() {
            if b.tag.is_none() {
                b.tag = non_null_str(tag_str);
            }
        }
    }

    if b.package.is_empty() {
        return None;
    }
    if b.key.is_empty() {
        b.key = format!(
            "0|{}|{}|{}|0",
            b.package,
            b.id.unwrap_or(0),
            b.tag.as_deref().unwrap_or("null")
        );
    }

    let get_extra = |name: &str| -> Option<String> {
        b.extras
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .and_then(|(_, v)| clean_extra_value(v))
            .filter(|v| !v.is_empty())
    };

    let text_lines = get_extra("android.textLines").map(|s| {
        s.strip_prefix('[')
            .and_then(|r| r.strip_suffix(']'))
            .unwrap_or(&s)
            .to_owned()
    });

    let title = get_extra("android.title")
        .or_else(|| get_extra("android.title.big"))
        .or_else(|| get_extra("android.conversationTitle"))
        .unwrap_or_default();

    let text = get_extra("android.text")
        .or_else(|| get_extra("android.bigText"))
        .or(text_lines)
        .or_else(|| get_extra("android.subText"))
        .or_else(|| get_extra("android.summaryText"))
        .or_else(|| get_extra("android.infoText"))
        .or(b.ticker_text)
        .unwrap_or_default();

    let big_text = get_extra("android.bigText").filter(|t| t != &text);
    let sub_text = get_extra("android.subText").filter(|t| t != &text && t != &title);
    let app_name = app_name_for_package(&b.package).map(str::to_owned);

    let flags = b.flags.unwrap_or(0);
    let ongoing = (flags & FLAG_ONGOING_EVENT) != 0;
    let clearable = (flags & (FLAG_ONGOING_EVENT | FLAG_NO_CLEAR)) == 0;

    Some(NotificationItem {
        key: b.key,
        package: b.package,
        app_name,
        title,
        text,
        big_text,
        sub_text,
        post_time_ms: b.post_time_ms.unwrap_or(0),
        ongoing,
        clearable,
        id: b.id,
        tag: b.tag,
        channel: b.channel,
        category: b.category,
    })
}

fn extract_token<'a>(line: &'a str, key: &str, delims: &[char]) -> Option<&'a str> {
    let mut search_from = 0;
    while let Some(rel) = line[search_from..].find(key) {
        let pos = search_from + rel;
        let boundary = pos == 0
            || line[..pos]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_whitespace() || matches!(c, '(' | ':' | ',' | '{'));
        if boundary {
            let val_start = pos + key.len();
            let rest = &line[val_start..];
            let val_end = rest.find(|c| delims.contains(&c)).unwrap_or(rest.len());
            let val = &rest[..val_end];
            if !val.is_empty() {
                return Some(val);
            }
        }
        search_from = pos + key.len();
    }
    None
}

fn first_word(s: &str) -> &str {
    s.split_whitespace().next().unwrap_or("")
}

fn non_null_str(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() || s == "null" {
        None
    } else {
        Some(s.to_owned())
    }
}

fn parse_flags(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u32>().ok()
    }
}

fn parse_leading_i64(raw: &str) -> Option<i64> {
    let s = raw.trim();
    let end = s
        .char_indices()
        .take_while(|(i, c)| c.is_ascii_digit() || (*i == 0 && *c == '-'))
        .map(|(i, c)| i + c.len_utf8())
        .last()
        .unwrap_or(0);
    if end == 0 {
        return None;
    }
    s[..end].parse::<i64>().ok()
}

fn is_redacted_placeholder(s: &str) -> bool {
    if let Some((_, rest)) = s.split_once(" [length=") {
        if let Some(num) = rest.strip_suffix(']') {
            return num.bytes().all(|b| b.is_ascii_digit());
        }
    }
    s.starts_with("CharSequence[] [") && s.ends_with(']')
}

fn clean_extra_value(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s == "null" || is_redacted_placeholder(s) {
        return None;
    }
    for prefix in [
        "String (",
        "CharSequence (",
        "SpannableString (",
        "SpannedString (",
    ] {
        if let Some(inner) = s.strip_prefix(prefix) {
            let inner = inner.strip_suffix(')').unwrap_or(inner);
            return Some(inner.to_owned());
        }
    }
    Some(s.to_owned())
}

fn is_extras_key(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphabetic() {
        return false;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '$')) {
        return false;
    }
    key.contains('.')
}

fn is_record_field_line(trimmed: &str) -> bool {
    const RECORD_FIELDS: &[&str] = &[
        "uid=",
        "userId=",
        "opPkg=",
        "pkg=",
        "icon=",
        "flags=",
        "pri=",
        "key=",
        "seen=",
        "groupKey=",
        "fullscreenIntent=",
        "contentIntent=",
        "deleteIntent=",
        "number=",
        "when=",
        "postTime=",
        "mPostTime=",
        "tickerText=",
        "contentView=",
        "bigContentView=",
        "headsUpContentView=",
        "color=",
        "timeoutAfter=",
        "stats=",
        "mContactAffinity=",
        "mRecentlyIntrusive=",
        "mPackagePriority=",
        "mPackageVisibility=",
        "mSystemImportance=",
        "mImportance=",
        "mSound=",
        "mVibrate=",
        "mAttributes=",
        "mLight=",
        "mShowBadge=",
        "mColorized=",
        "mIsInterruptive=",
        "mAllowBubble=",
        "mProposedImportance=",
        "mSensitiveContent=",
        "mCanceled=",
        "mChannel=",
        "mCategory=",
        "mRankingTimeMs=",
        "mCreationTimeMs=",
        "mUpdateTimeMs=",
        "mInterruptionTimeMs=",
        "mSuppressedVisualEffects=",
        "mGlobalSortKey=",
        "mOverrideGroupKey=",
        "mNotification=",
        "channel=",
        "category=",
        "id=",
        "tag=",
        "extras=",
    ];
    RECORD_FIELDS.iter().any(|f| trimmed.starts_with(f))
}

fn parse_inline_bundle(raw: &str) -> Vec<(String, String)> {
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix("Bundle[") {
        s = rest.strip_suffix(']').unwrap_or(rest);
    }
    if let Some(rest) = s.strip_prefix('{') {
        s = rest.strip_suffix('}').unwrap_or(rest);
    }
    let bytes = s.as_bytes();
    let mut keys: Vec<(usize, usize, String)> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let at_boundary = i == 0
            || bytes[i - 1] == b'{'
            || bytes[i - 1] == b','
            || (bytes[i - 1] == b' ' && i >= 2 && bytes[i - 2] == b',');
        if at_boundary && bytes[i].is_ascii_alphabetic() {
            let start = i;
            let mut j = i;
            while j < bytes.len()
                && (bytes[j].is_ascii_alphanumeric()
                    || matches!(bytes[j], b'.' | b'_' | b'-' | b'$'))
            {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'=' {
                let candidate = &s[start..j];
                if is_extras_key(candidate) {
                    keys.push((start, j, candidate.to_owned()));
                    i = j + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    let mut out = Vec::with_capacity(keys.len());
    for idx in 0..keys.len() {
        let (_, eq_pos, ref key) = keys[idx];
        let val_start = eq_pos + 1;
        let val_end = if idx + 1 < keys.len() {
            let mut end = keys[idx + 1].0;
            if end > val_start && bytes[end - 1] == b' ' {
                end -= 1;
            }
            if end > val_start && bytes[end - 1] == b',' {
                end -= 1;
            }
            end
        } else {
            s.len()
        };
        out.push((key.clone(), s[val_start..val_end].trim().to_owned()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const AOSP_DUMP: &str = r#"Current Notification Manager state:
  Notification List:
    NotificationRecord(0x0a1b2c3d: pkg=com.tencent.mm user=UserHandle{0} id=4201 tag=null importance=4 key=0|com.tencent.mm|4201|null|10234: Notification(channel=messages shortcut=null contentView=null vibrate=null sound=null defaults=0x0 flags=0x10 color=0xff00ff00 category=msg groupKey=0|com.tencent.mm|g:ranker_group actions=2 vis=PRIVATE))
      uid=10234 userId=0
      opPkg=com.tencent.mm
      flags=0x10
      key=0|com.tencent.mm|4201|null|10234
      seen=false
      when=1735000300000
      extras={
        android.title=String (张三)
        android.text=String (今晚一起吃饭吗？
有空记得回我)
        android.bigText=String (今晚一起吃饭吗？
有空记得回我
老地方见)
        android.subText=String (项目讨论群)
        android.template=String (android.app.Notification$BigTextStyle)
        android.showWhen=Boolean (true)
      }
      stats=SingleNotificationStats{posttimeElapsedMs=1000, posttimeToFirstClickMs=-1}
    NotificationRecord(0x0b2c3d4e: pkg=com.google.android.apps.messaging user=UserHandle{0} id=100 tag=sms importance=4 key=0|com.google.android.apps.messaging|100|sms|10150: Notification(channel=sms_channel flags=0x10 category=msg vis=PRIVATE))
      uid=10150 userId=0
      flags=0x10
      when=1735000400000 (2026-12-24 10:00:00.000)
      extras={
        android.title=String (10690000)
        android.text=String (【测试服务】验证码 654321，5 分钟内有效，请勿泄露。)
      }
    NotificationRecord(0x0c3d4e5f: pkg=android user=UserHandle{0} id=26 tag=null importance=2 key=0|android|26|null|1000: Notification(channel=DEVELOPER flags=0x62 vis=PUBLIC))
      uid=1000 userId=0
      flags=0x62
      when=1735000100000
      extras={
        android.title=String (已开启 USB 调试)
        android.text=String (点按即可关闭 USB 调试)
      }
    NotificationRecord(0x0d4e5f60: pkg=com.sankuai.meituan user=UserHandle{0} id=888 tag=order importance=3 key=0|com.sankuai.meituan|888|order|10300: Notification(channel=delivery flags=0x02 category=status vis=PUBLIC))
      uid=10300 userId=0
      when=1735000200000
      extras={
        android.title=String (外卖配送中)
        android.text=String (骑手距您约 500 米)
      }
  Usage Stats:
    AggregatedStats{
      key='com.tencent.mm',
      numPostedByApp=12,
    }
  Notification History:
    NotificationRecord(0x0ffffffff: pkg=com.old.history user=UserHandle{0} id=1 tag=null importance=3 key=0|com.old.history|1|null|10001)
      when=1734990000000
      extras={
        android.title=String (历史通知不应出现)
        android.text=String (已被划掉)
      }
"#;

    #[test]
    fn parses_aosp_multi_notification_dump_with_multiline_chinese_and_sorts_newest_first() {
        let items = parse_dumpsys_notifications(AOSP_DUMP);
        assert_eq!(
            items.len(),
            4,
            "history section must be excluded: {items:#?}"
        );

        assert_eq!(items[0].package, "com.google.android.apps.messaging");
        assert_eq!(items[0].app_name.as_deref(), Some("短信 (Messages)"));
        assert_eq!(items[0].title, "10690000");
        assert_eq!(
            items[0].text,
            "【测试服务】验证码 654321，5 分钟内有效，请勿泄露。"
        );
        assert_eq!(items[0].post_time_ms, 1_735_000_400_000);
        assert_eq!(items[0].id, Some(100));
        assert_eq!(items[0].tag.as_deref(), Some("sms"));
        assert_eq!(items[0].channel.as_deref(), Some("sms_channel"));
        assert_eq!(items[0].category.as_deref(), Some("msg"));
        assert!(!items[0].ongoing);
        assert!(items[0].clearable);

        assert_eq!(items[1].package, "com.tencent.mm");
        assert_eq!(items[1].app_name.as_deref(), Some("微信 (WeChat)"));
        assert_eq!(items[1].title, "张三");
        assert_eq!(items[1].text, "今晚一起吃饭吗？\n有空记得回我");
        assert_eq!(
            items[1].big_text.as_deref(),
            Some("今晚一起吃饭吗？\n有空记得回我\n老地方见")
        );
        assert_eq!(items[1].sub_text.as_deref(), Some("项目讨论群"));
        assert_eq!(items[1].key, "0|com.tencent.mm|4201|null|10234");
        assert_eq!(items[1].id, Some(4201));
        assert!(!items[1].ongoing);
        assert!(items[1].clearable);

        assert_eq!(items[2].package, "com.sankuai.meituan");
        assert_eq!(items[2].app_name.as_deref(), Some("美团 (Meituan)"));
        assert!(items[2].ongoing);
        assert!(!items[2].clearable);

        assert_eq!(items[3].package, "android");
        assert_eq!(
            items[3].app_name.as_deref(),
            Some("Android 系统 (Android System)")
        );
        assert!(items[3].ongoing);
        assert!(!items[3].clearable);

        assert!(items.iter().all(|n| n.package != "com.old.history"));
    }

    #[test]
    fn parses_coloros_and_miui_inline_bundle_and_field_order_variants() {
        let dump = r#"Current Notification Manager state:
  Notification List:
    NotificationRecord(0x01112222: pkg=com.xingin.xhs user=UserHandle{0} id=77 tag=null importance=4 key=0|com.xingin.xhs|77|null|10400: Notification(channel=social flags=0x10 vis=PRIVATE))
      extras={
        Bundle[{android.title=测试作者, android.text=你好, 这是一条带逗号的消息, android.bigText=第一行
第二行, android.subText=null}]
      }
      when=1735000500000
      flags=0x10
      key=0|com.xingin.xhs|77|null|10400
    NotificationRecord(0x03334444: pkg=com.miui.calculator user=UserHandle{0} id=9 tag=tip importance=2 key=0|com.miui.calculator|9|tip|10199: Notification(channel=tools flags=0x20 vis=PUBLIC))
      when=1735000100000
      extras={android.title=计算完成, android.text=1 + 1 = 2}
"#;
        let items = parse_dumpsys_notifications(dump);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].package, "com.xingin.xhs");
        assert_eq!(items[0].app_name.as_deref(), Some("小红书 (RedNote)"));
        assert_eq!(items[0].title, "测试作者");
        assert_eq!(items[0].text, "你好, 这是一条带逗号的消息");
        assert_eq!(items[0].big_text.as_deref(), Some("第一行\n第二行"));
        assert_eq!(items[0].post_time_ms, 1_735_000_500_000);

        assert_eq!(items[1].package, "com.miui.calculator");
        assert_eq!(items[1].app_name.as_deref(), Some("计算器 (Calculator)"));
        assert_eq!(items[1].title, "计算完成");
        assert_eq!(items[1].text, "1 + 1 = 2");
        assert!(
            !items[1].ongoing,
            "FLAG_NO_CLEAR alone is not FLAG_ONGOING_EVENT"
        );
        assert!(
            !items[1].clearable,
            "FLAG_NO_CLEAR makes notification non-clearable"
        );
    }

    #[test]
    fn handles_empty_title_empty_body_redacted_values_and_malformed_lines() {
        let dump = r#"Current Notification Manager state:
  Notification List:
    NotificationRecord(0x01: pkg=com.example.empty user=UserHandle{0} id=1 tag=null key=0|com.example.empty|1|null|10001: Notification(flags=0x0))
      when=1735000000000
      extras={
        android.title=null
        android.text=String ()
        android.subText=String [length=14]
      }
    NotificationRecord(0x02: pkg=com.example.broken user=UserHandle{0} id=2 tag=null key=0|com.example.broken|2|null|10002: Notification(flags=16))
      garbage line without equals
      extras={
        android.title=String (未闭合 extras 标题)
        android.text=CharSequence (第一行

第三行)
      when=1735000060000
      flags=0x2
    NotificationRecord(0x03: id=3 tag=null)
      when=1735000070000
      extras={
        android.title=String (缺少包名应跳过)
      }
    NotificationRecord(0x04: user=UserHandle{0} key=0|com.example.fromkey|44|tagged|10044)
      opPkg=com.example.fromkey
      when=1735000080000
      tickerText=来自 ticker 的正文
      extras={
      }
"#;
        let items = parse_dumpsys_notifications(dump);
        assert_eq!(
            items.len(),
            3,
            "record without package must be skipped: {items:#?}"
        );

        assert_eq!(items[0].package, "com.example.fromkey");
        assert_eq!(items[0].id, Some(44));
        assert_eq!(items[0].tag.as_deref(), Some("tagged"));
        assert_eq!(items[0].key, "0|com.example.fromkey|44|tagged|10044");
        assert_eq!(items[0].title, "");
        assert_eq!(items[0].text, "来自 ticker 的正文");
        assert!(items[0].clearable);
        assert!(!items[0].ongoing);

        assert_eq!(items[1].package, "com.example.broken");
        assert_eq!(items[1].title, "未闭合 extras 标题");
        assert_eq!(items[1].text, "第一行\n\n第三行");
        assert_eq!(items[1].post_time_ms, 1_735_000_060_000);
        assert!(items[1].ongoing);
        assert!(!items[1].clearable);

        assert_eq!(items[2].package, "com.example.empty");
        assert_eq!(items[2].title, "");
        assert_eq!(items[2].text, "");
        assert!(items[2].clearable);
        assert!(!items[2].ongoing);
    }

    #[test]
    fn parses_bare_notification_record_without_list_header() {
        let snippet = r#"NotificationRecord(0x05: pkg=com.tencent.mobileqq user=UserHandle{0} id=9 tag=null importance=4 key=0|com.tencent.mobileqq|9|null|10100: Notification(channel=qq flags=0x10))
  when=1735000900000
  extras={
    android.conversationTitle=String (测试群)
    android.textLines=[第一条消息, 第二条消息]
  }"#;
        let items = parse_dumpsys_notifications(snippet);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].app_name.as_deref(), Some("QQ"));
        assert_eq!(items[0].title, "测试群");
        assert_eq!(items[0].text, "第一条消息, 第二条消息");
    }

    #[test]
    fn filters_ongoing_and_package_alias_without_hiding_by_default() {
        let all = parse_dumpsys_notifications(AOSP_DUMP);
        assert_eq!(all.len(), 4);
        assert_eq!(
            filter_notifications(all.clone(), true, None, "OPPO").len(),
            4
        );

        let non_ongoing = filter_notifications(all.clone(), false, None, "OPPO");
        assert_eq!(non_ongoing.len(), 2);
        assert!(non_ongoing.iter().all(|n| !n.ongoing));

        let wechat = filter_notifications(all.clone(), true, Some("微信"), "OPPO");
        assert_eq!(wechat.len(), 1);
        assert_eq!(wechat[0].package, "com.tencent.mm");

        let meituan = filter_notifications(all, false, Some("com.sankuai.meituan"), "OPPO");
        assert!(
            meituan.is_empty(),
            "ongoing meituan notification filtered out"
        );
    }

    #[test]
    fn formats_utc_and_relative_timestamps() {
        assert_eq!(
            format_utc_timestamp(1_700_000_000_000),
            "2023-11-14 22:13:20Z"
        );
        assert_eq!(format_utc_timestamp(0), "unknown");
        assert_eq!(format_relative_time(1_000_000, 1_030_000), "30s ago");
        assert_eq!(
            format_relative_time(1_000_000, 1_000_000 + 300_000),
            "5m ago"
        );
        assert_eq!(
            format_relative_time(1_000_000, 1_000_000 + 7_200_000),
            "2h ago"
        );
        assert_eq!(
            format_relative_time(1_000_000, 1_000_000 + 172_800_000),
            "2d ago"
        );
        assert_eq!(format_relative_time(0, 1_000_000), "unknown");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn read_notifications_falls_back_when_noredact_is_unsupported() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("calls.log");
        let fake_adb = tmp.path().join("adb");
        let script = format!(
            r#"#!/bin/sh
echo "$4" >> "{log}"
case "$4" in
  "dumpsys notification --noredact")
    echo "Unknown argument: --noredact; use -h for help"
    exit 0
    ;;
  "dumpsys notification")
    cat <<'EOF'
Current Notification Manager state:
  Notification List:
    NotificationRecord(0x01: pkg=com.tencent.mm user=UserHandle{{0}} id=1 tag=null key=0|com.tencent.mm|1|null|10001: Notification(flags=0x10))
      when=1735000000000
      extras={{
        android.title=String [length=2]
        android.text=String [length=8]
      }}
EOF
    exit 0
    ;;
esac
exit 1
"#,
            log = log.display()
        );
        std::fs::write(&fake_adb, script).unwrap();
        std::fs::set_permissions(&fake_adb, std::fs::Permissions::from_mode(0o755)).unwrap();
        let adb = Adb::new(fake_adb);

        let items = read_notifications(&adb, "<device-serial>", true, None)
            .await
            .unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].package, "com.tencent.mm");
        assert_eq!(items[0].title, "");
        assert_eq!(items[0].text, "");

        let calls = std::fs::read_to_string(&log).unwrap();
        assert!(calls.contains("dumpsys notification --noredact"));
        assert!(calls.lines().any(|l| l == "dumpsys notification"));
    }
}
