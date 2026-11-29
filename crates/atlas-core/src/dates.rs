// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Working out when a photo or video was captured, and how sure we are.
//!
//! Times are "wall clock" seconds: the local date and time at the place of
//! capture, stored as if it were UTC.

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum DateSource {
    #[default]
    None,
    /// When the file was last written. Copying and editing change it.
    Modified,
    FileName,
    /// The date the video container reports. Time zones vary by device.
    Container,
    /// The camera's own record inside the photo.
    Camera,
}

impl DateSource {
    pub fn confidence(self) -> f32 {
        match self {
            DateSource::Camera => 0.95,
            DateSource::Container => 0.85,
            DateSource::FileName => 0.75,
            DateSource::Modified => 0.3,
            DateSource::None => 0.0,
        }
    }
    pub fn describe(self) -> &'static str {
        match self {
            DateSource::Camera => "date recorded by the camera",
            DateSource::Container => "date stored in the video",
            DateSource::FileName => "date in the file name",
            DateSource::Modified => "file modified date only",
            DateSource::None => "no date",
        }
    }
    pub fn from_key(s: &str) -> DateSource {
        serde_json::from_value(serde_json::Value::String(s.into())).unwrap_or_default()
    }
    pub fn key(self) -> &'static str {
        match self {
            DateSource::Camera => "camera",
            DateSource::Container => "container",
            DateSource::FileName => "fileName",
            DateSource::Modified => "modified",
            DateSource::None => "none",
        }
    }
}

pub fn wall(d: NaiveDateTime) -> i64 {
    d.and_utc().timestamp()
}

pub fn from_wall(t: i64) -> NaiveDateTime {
    DateTime::from_timestamp(t, 0).unwrap_or_default().naive_utc()
}

/// Convert a true UTC instant to this computer's wall clock time.
pub fn utc_to_wall(t: i64) -> i64 {
    DateTime::from_timestamp(t, 0)
        .map(|d| wall(d.with_timezone(&Local).naive_local()))
        .unwrap_or(t)
}

pub fn plausible(d: NaiveDateTime) -> bool {
    d.year() >= 1990 && d.year() <= chrono::Utc::now().year() + 1
}

/// Find a capture date inside a file name such as `IMG_20231015_183000.jpg`,
/// `IMG-20231015-WA0003.jpg` or `Screenshot 2023-10-15 at 18.30.00.png`.
pub fn from_file_name(name: &str) -> Option<i64> {
    // Split into runs of digits, remembering where each starts and ends.
    let b = name.as_bytes();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() {
            let s = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            runs.push((s, i));
        } else {
            i += 1;
        }
    }
    let text = |r: (usize, usize)| &name[r.0..r.1];
    let num = |s: &str| s.parse::<u32>().unwrap_or(u32::MAX);
    for (k, &r) in runs.iter().enumerate() {
        let (date, next) = if r.1 - r.0 == 8 || r.1 - r.0 == 14 {
            let t = text(r);
            let d = NaiveDate::from_ymd_opt(num(&t[0..4]) as i32, num(&t[4..6]), num(&t[6..8]));
            (d, k + 1)
        } else if r.1 - r.0 == 4 && k + 2 < runs.len() {
            let (m, d) = (runs[k + 1], runs[k + 2]);
            let sep = |a: usize, c: usize| c == a + 1 && matches!(b[a], b'-' | b'_' | b'.');
            if m.1 - m.0 != 2 || d.1 - d.0 != 2 || !sep(r.1, m.0) || !sep(m.1, d.0) {
                continue;
            }
            let d = NaiveDate::from_ymd_opt(num(text(r)) as i32, num(text(m)), num(text(d)));
            (d, k + 3)
        } else {
            continue;
        };
        let Some(date) = date else { continue };
        let mut time = (12, 0, 0);
        if r.1 - r.0 == 14 {
            let t = text(r);
            time = (num(&t[8..10]), num(&t[10..12]), num(&t[12..14]));
        } else if let Some(&n) = runs.get(next) {
            let t = text(n);
            if t.len() == 6 || t.len() == 9 {
                time = (num(&t[0..2]), num(&t[2..4]), num(&t[4..6]));
            } else if t.len() == 2 {
                if let (Some(&m), Some(&s)) = (runs.get(next + 1), runs.get(next + 2)) {
                    if m.1 - m.0 == 2 && s.1 - s.0 == 2 {
                        time = (num(t), num(text(m)), num(text(s)));
                    }
                }
            }
        }
        let dt = date
            .and_hms_opt(time.0, time.1, time.2)
            .or_else(|| date.and_hms_opt(12, 0, 0))?;
        if plausible(dt) {
            return Some(wall(dt));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(name: &str) -> Option<String> {
        from_file_name(name).map(|t| from_wall(t).format("%Y-%m-%d %H:%M:%S").to_string())
    }

    #[test]
    fn common_camera_and_phone_names() {
        assert_eq!(fmt("IMG_20231015_183005.jpg").unwrap(), "2023-10-15 18:30:05");
        assert_eq!(fmt("IMG-20240408-WA0003.jpg").unwrap(), "2024-04-08 12:00:00");
        assert_eq!(fmt("PXL_20231015_183005123.mp4").unwrap(), "2023-10-15 18:30:05");
        assert_eq!(
            fmt("WhatsApp Image 2023-10-15 at 18.30.05.jpeg").unwrap(),
            "2023-10-15 18:30:05"
        );
        assert_eq!(fmt("DSC_0042.jpg"), None);
        assert_eq!(fmt("order 123456789012.pdf"), None);
        assert_eq!(fmt("IMG_20241315_000000.jpg"), None);
    }
}
