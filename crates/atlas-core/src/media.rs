// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Photo, video and audio metadata, and the local media index.

use crate::classify::Kind;
use crate::dates::{self, DateSource};
use crate::scan::{self, Options};
use crate::util::{self, extension_of, long_path, path_key, Cancel};
use crate::winfs;
use anyhow::Result;
use chrono::NaiveDateTime;
use rusqlite::{params, Connection, Row};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Info {
    pub taken: Option<i64>,
    pub taken_source: DateSource,
    pub width: u32,
    pub height: u32,
    pub duration_ms: u64,
    pub camera: String,
    pub artist: String,
    pub album: String,
    pub title: String,
}

/// COM must be initialised on every thread that asks Windows about a file.
pub struct Com(bool);
impl Com {
    pub fn init() -> Com {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        // SAFETY: balanced by CoUninitialize in Drop when it succeeded.
        Com(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: matches a successful CoInitializeEx on this thread.
            unsafe { windows::Win32::System::Com::CoUninitialize() }
        }
    }
}

fn read_exif(path: &Path, info: &mut Info) -> Option<()> {
    use exif::{In, Tag, Value};
    let file = std::fs::File::open(long_path(path)).ok()?;
    let data = exif::Reader::new()
        .read_from_container(&mut std::io::BufReader::new(file))
        .ok()?;
    let ascii = |tag: Tag| -> Option<String> {
        match &data.get_field(tag, In::PRIMARY)?.value {
            Value::Ascii(v) => v
                .first()
                .map(|b| {
                    String::from_utf8_lossy(b)
                        .trim_matches(['\0', ' '])
                        .to_string()
                })
                .filter(|s| !s.is_empty()),
            _ => None,
        }
    };
    for tag in [Tag::DateTimeOriginal, Tag::DateTimeDigitized] {
        if let Some(s) = ascii(tag) {
            if let Ok(d) = NaiveDateTime::parse_from_str(&s, "%Y:%m:%d %H:%M:%S") {
                if dates::plausible(d) {
                    info.taken = Some(dates::wall(d));
                    info.taken_source = DateSource::Camera;
                    break;
                }
            }
        }
    }
    let make = ascii(Tag::Make).unwrap_or_default();
    let model = ascii(Tag::Model).unwrap_or_default();
    info.camera = if model.to_lowercase().starts_with(&make.to_lowercase()) {
        model
    } else {
        format!("{make} {model}").trim().to_string()
    };
    let number = |tag: Tag| {
        data.get_field(tag, In::PRIMARY)
            .and_then(|f| f.value.get_uint(0))
            .unwrap_or(0)
    };
    info.width = number(Tag::PixelXDimension);
    info.height = number(Tag::PixelYDimension);
    Some(())
}

/// Ask the Windows property system, which uses the codecs installed on the PC.
fn read_properties(path: &Path, kind: Kind, info: &mut Info) -> windows::core::Result<()> {
    use windows::core::{HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::Com::StructuredStorage::{
        PropVariantToFileTime, PropVariantToStringAlloc, PropVariantToUInt64, PROPVARIANT,
    };
    use windows::Win32::System::Variant::PSTF_UTC;
    use windows::Win32::UI::Shell::PropertiesSystem::*;

    let name = HSTRING::from(util::strip_verbatim(&path.to_string_lossy()));
    // SAFETY: the string outlives the call; COM is initialised by the caller.
    let store: IPropertyStore =
        unsafe { SHGetPropertyStoreFromParsingName(PCWSTR(name.as_ptr()), None, GPS_DEFAULT)? };
    let get = |property: &str| -> Option<PROPVARIANT> {
        let n = HSTRING::from(property);
        let mut key = PROPERTYKEY::default();
        // SAFETY: valid string and out pointer.
        unsafe {
            PSGetPropertyKeyFromName(PCWSTR(n.as_ptr()), &mut key).ok()?;
            store.GetValue(&key).ok().filter(|v| !v.is_empty())
        }
    };
    let number = |p: &str| {
        // SAFETY: the variant is valid.
        get(p).and_then(|v| unsafe { PropVariantToUInt64(&v) }.ok())
    };
    let text = |p: &str| -> String {
        let Some(v) = get(p) else {
            return String::new();
        };
        // SAFETY: the returned string is freed after it is copied.
        unsafe {
            match PropVariantToStringAlloc(&v) {
                Ok(s) => {
                    let s: PWSTR = s;
                    let out = s.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(s.0 as *const _));
                    out.trim().to_string()
                }
                Err(_) => String::new(),
            }
        }
    };
    let time = |p: &str| -> Option<i64> {
        let v = get(p)?;
        // SAFETY: the variant is valid.
        let ft = unsafe { PropVariantToFileTime(&v, PSTF_UTC) }.ok()?;
        let raw = ((ft.dwHighDateTime as i64) << 32) | ft.dwLowDateTime as i64;
        let t = dates::utc_to_wall(util::filetime_to_unix(raw));
        dates::plausible(dates::from_wall(t)).then_some(t)
    };

    match kind {
        Kind::Video => {
            info.width = number("System.Video.FrameWidth").unwrap_or(0) as u32;
            info.height = number("System.Video.FrameHeight").unwrap_or(0) as u32;
            if let Some(t) = time("System.Media.DateEncoded") {
                info.taken = Some(t);
                info.taken_source = DateSource::Container;
            }
        }
        Kind::Image => {
            if info.width == 0 {
                info.width = number("System.Image.HorizontalSize").unwrap_or(0) as u32;
                info.height = number("System.Image.VerticalSize").unwrap_or(0) as u32;
            }
            if info.taken.is_none() {
                if let Some(t) = time("System.Photo.DateTaken") {
                    info.taken = Some(t);
                    info.taken_source = DateSource::Camera;
                }
            }
            if info.camera.is_empty() {
                info.camera = text("System.Photo.CameraModel");
            }
        }
        _ => {}
    }
    if matches!(kind, Kind::Video | Kind::Audio) {
        info.duration_ms = number("System.Media.Duration").unwrap_or(0) / 10_000;
        info.title = text("System.Title");
    }
    if kind == Kind::Audio {
        info.artist = text("System.Music.AlbumArtist");
        if info.artist.is_empty() {
            info.artist = text("System.Music.Artist");
        }
        info.album = text("System.Music.AlbumTitle");
    }
    Ok(())
}

/// Read what a file says about itself. Never modifies it and never opens a
/// file that exists only in the cloud.
pub fn read_info(path: &Path, kind: Kind, attributes: u32, modified: i64) -> Info {
    let mut info = Info::default();
    let cloud = winfs::is_cloud_only(attributes);
    if !cloud && matches!(kind, Kind::Image | Kind::Video | Kind::Audio) {
        if kind == Kind::Image {
            read_exif(path, &mut info);
        }
        let need_more = kind != Kind::Image || info.taken.is_none() || info.width == 0;
        if need_more {
            // A missing codec leaves fields empty, which is handled below.
            let _ = read_properties(path, kind, &mut info);
        }
    }
    let name = util::file_name_of(&path.to_string_lossy());
    if let Some(from_name) = dates::from_file_name(&name) {
        // A video's stored date is often in another time zone or the date it
        // was exported. The name wins when the two disagree by over two days.
        let disagrees = info.taken_source == DateSource::Container
            && info.taken.is_some_and(|t| (t - from_name).abs() > 2 * 86_400);
        if info.taken.is_none() || disagrees {
            info.taken = Some(from_name);
            info.taken_source = DateSource::FileName;
        }
    }
    if info.taken.is_none() && modified > 0 {
        info.taken = Some(dates::utc_to_wall(modified));
        info.taken_source = DateSource::Modified;
    }
    info
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub modified: i64,
    pub kind: String,
    pub taken: Option<i64>,
    pub taken_source: String,
    pub width: u32,
    pub height: u32,
    pub duration_ms: u64,
    pub camera: String,
    pub event: String,
    pub sub_event: String,
    pub added: i64,
}

const COLUMNS: &str = "path, size, mtime, kind, taken, taken_source, width, height, duration_ms, camera, event, sub_event, added";

fn row_to_item(r: &Row) -> rusqlite::Result<Item> {
    let path: String = r.get(0)?;
    Ok(Item {
        name: util::file_name_of(&path),
        path,
        size: r.get::<_, i64>(1)? as u64,
        modified: r.get(2)?,
        kind: r.get(3)?,
        taken: r.get(4)?,
        taken_source: r.get(5)?,
        width: r.get(6)?,
        height: r.get(7)?,
        duration_ms: r.get::<_, i64>(8)? as u64,
        camera: r.get(9)?,
        event: r.get(10)?,
        sub_event: r.get(11)?,
        added: r.get(12)?,
    })
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexProgress {
    pub done: u64,
    pub total: u64,
    pub current: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexResult {
    pub found: u64,
    pub new_or_changed: u64,
    pub removed: u64,
}

/// Add the photos and videos under `folder` to the library. Files that have not
/// changed since last time are not read again.
pub fn index_folder(
    conn: &mut Connection,
    folder: &str,
    opts: &Options,
    cancel: &Cancel,
    mut on_progress: impl FnMut(&IndexProgress),
) -> Result<IndexResult> {
    let tree = scan::scan(folder, opts, cancel, |p| {
        on_progress(&IndexProgress {
            done: 0,
            total: 0,
            current: p.current.clone(),
        })
    })?;
    cancel.check()?;
    let mut files = Vec::new();
    tree.walk(0, |id, n| {
        // Application, game and project artwork is not part of a photo library.
        if n.is_dir() {
            use crate::classify::Category::*;
            return !matches!(n.category(), System | Apps | AppData | Games | Projects | Temporary);
        }
        let kind = n.kind();
        if matches!(kind, Kind::Image | Kind::Video)
            && n.attributes & (winfs::ATTR_HIDDEN | winfs::ATTR_SYSTEM) == 0
            && !matches!(extension_of(&n.name).as_str(), "ico" | "svg" | "psd")
        {
            files.push((id, kind));
        }
        true
    });

    let mut result = IndexResult {
        found: files.len() as u64,
        ..Default::default()
    };
    let total = files.len() as u64;
    let mut seen = std::collections::HashSet::with_capacity(files.len());
    let _com = Com::init();
    for chunk in files.chunks(64) {
        cancel.check()?;
        let mut fresh = Vec::new();
        for &(id, kind) in chunk {
            let node = &tree.nodes[id as usize];
            let path = tree.path(id);
            let key = path_key(&path);
            seen.insert(key.clone());
            let known: bool = conn
                .prepare_cached("SELECT 1 FROM media WHERE key=?1 AND size=?2 AND mtime=?3")?
                .exists(params![key, node.size as i64, node.modified])?;
            if !known {
                let info = read_info(Path::new(&path), kind, node.attributes, node.modified);
                fresh.push((key, path, node.size, node.modified, kind, info));
            }
        }
        let tx = conn.transaction()?;
        for (key, path, size, mtime, kind, i) in &fresh {
            tx.prepare_cached(
                "INSERT INTO media(key, path, size, mtime, kind, taken, taken_source, width,
                    height, duration_ms, camera, added)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
                 ON CONFLICT(key) DO UPDATE SET path=?2, size=?3, mtime=?4, kind=?5, taken=?6,
                    taken_source=?7, width=?8, height=?9, duration_ms=?10, camera=?11, phash=NULL",
            )?
            .execute(params![
                key,
                path,
                *size as i64,
                mtime,
                if *kind == Kind::Video { "video" } else { "photo" },
                i.taken,
                i.taken_source.key(),
                i.width,
                i.height,
                i.duration_ms as i64,
                i.camera,
                util::now_unix()
            ])?;
        }
        tx.commit()?;
        result.new_or_changed += fresh.len() as u64;
        on_progress(&IndexProgress {
            done: seen.len() as u64,
            total,
            current: folder.to_string(),
        });
    }
    // Forget files that have gone, but only inside folders we could read.
    if tree.meta.coverage.complete() {
        let stale: Vec<String> = {
            let mut q = conn.prepare("SELECT key FROM media")?;
            let rows = q.query_map([], |r| r.get::<_, String>(0))?;
            rows.filter_map(|r| r.ok())
                .filter(|k| util::is_within(k, folder) && !seen.contains(k))
                .collect()
        };
        for key in stale {
            result.removed += conn.execute("DELETE FROM media WHERE key=?1", [key])? as u64;
        }
    }
    Ok(result)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Query {
    pub kind: String,
    pub year: Option<i32>,
    pub month: Option<u32>,
    pub event: Option<String>,
    pub sub_event: Option<String>,
    pub search: String,
    pub camera: String,
    /// Only media not yet filed into an event.
    pub unorganised: bool,
    /// newest | oldest | largest | added
    pub sort: String,
    pub offset: u64,
    pub limit: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub total: u64,
    pub items: Vec<Item>,
}

pub fn query(conn: &Connection, q: &Query) -> Result<Page> {
    let mut wh = vec!["1=1".to_string()];
    let mut args: Vec<rusqlite::types::Value> = Vec::new();
    let mut add = |clause: &str, v: String| {
        args.push(v.into());
        wh.push(clause.replace('?', &format!("?{}", args.len())));
    };
    if q.kind == "photo" || q.kind == "video" {
        add("kind = ?", q.kind.clone());
    }
    if let Some(y) = q.year {
        add(
            "strftime('%Y', taken, 'unixepoch') = ?",
            format!("{y:04}"),
        );
    }
    if let Some(m) = q.month {
        add("strftime('%m', taken, 'unixepoch') = ?", format!("{m:02}"));
    }
    if let Some(e) = &q.event {
        add("event = ?", e.clone());
    }
    if let Some(s) = &q.sub_event {
        add("sub_event = ?", s.clone());
    }
    if !q.search.trim().is_empty() {
        let esc = q
            .search
            .trim()
            .to_lowercase()
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        add("key LIKE ? ESCAPE '\\'", format!("%{esc}%"));
    }
    if !q.camera.is_empty() {
        add("camera = ?", q.camera.clone());
    }
    if q.unorganised {
        wh.push("event = ''".into());
    }
    let wh = wh.join(" AND ");
    let total: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM media WHERE {wh}"),
        rusqlite::params_from_iter(args.iter()),
        |r| r.get(0),
    )?;
    let order = match q.sort.as_str() {
        "oldest" => "taken ASC, key",
        "largest" => "size DESC, key",
        "added" => "added DESC, taken DESC",
        _ => "taken DESC, key",
    };
    let limit = if q.limit == 0 { 200 } else { q.limit.min(5000) };
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM media WHERE {wh} ORDER BY {order} LIMIT {limit} OFFSET {}",
        q.offset
    ))?;
    let items = stmt
        .query_map(rusqlite::params_from_iter(args.iter()), row_to_item)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Page {
        total: total as u64,
        items,
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Month {
    pub year: i32,
    pub month: u32,
    pub photos: u64,
    pub videos: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventSummary {
    pub event: String,
    pub sub_event: String,
    pub count: u64,
    pub cover: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub photos: u64,
    pub videos: u64,
    pub bytes: u64,
    pub unorganised: u64,
    pub months: Vec<Month>,
    pub events: Vec<EventSummary>,
    pub cameras: Vec<String>,
}

pub fn overview(conn: &Connection) -> Result<Overview> {
    let (photos, videos, bytes, unorganised): (i64, i64, i64, i64) = conn.query_row(
        "SELECT COALESCE(SUM(kind='photo'),0), COALESCE(SUM(kind='video'),0),
                COALESCE(SUM(size),0), COALESCE(SUM(event=''),0) FROM media",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let months = conn
        .prepare(
            "SELECT CAST(strftime('%Y', taken, 'unixepoch') AS INTEGER) y,
                    CAST(strftime('%m', taken, 'unixepoch') AS INTEGER) m,
                    SUM(kind='photo'), SUM(kind='video')
             FROM media WHERE taken IS NOT NULL GROUP BY y, m ORDER BY y DESC, m DESC",
        )?
        .query_map([], |r| {
            Ok(Month {
                year: r.get(0)?,
                month: r.get(1)?,
                photos: r.get::<_, i64>(2)? as u64,
                videos: r.get::<_, i64>(3)? as u64,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let events = conn
        .prepare(
            "SELECT event, sub_event, COUNT(*),
                    COALESCE(MIN(CASE WHEN kind='photo' THEN path END), MIN(path))
             FROM media WHERE event != '' GROUP BY event, sub_event ORDER BY event, sub_event",
        )?
        .query_map([], |r| {
            Ok(EventSummary {
                event: r.get(0)?,
                sub_event: r.get(1)?,
                count: r.get::<_, i64>(2)? as u64,
                cover: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let cameras = conn
        .prepare("SELECT DISTINCT camera FROM media WHERE camera != '' ORDER BY camera")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Overview {
        photos: photos as u64,
        videos: videos as u64,
        bytes: bytes as u64,
        unorganised: unorganised as u64,
        months,
        events,
        cameras,
    })
}

/// File a set of media under an event without moving anything.
pub fn assign(conn: &mut Connection, paths: &[String], event: &str, sub_event: &str) -> Result<()> {
    let tx = conn.transaction()?;
    for p in paths {
        tx.execute(
            "UPDATE media SET event=?2, sub_event=?3 WHERE key=?1",
            params![path_key(p), event, sub_event],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Keep library entries pointing at files after they are moved.
pub fn relocate(conn: &mut Connection, moves: &[(String, String)]) -> Result<()> {
    let tx = conn.transaction()?;
    for (from, to) in moves {
        let (old, new) = (path_key(from), path_key(to));
        if old != new {
            // A stale row at the destination describes a file that is gone.
            let moved: bool = tx
                .prepare_cached("SELECT 1 FROM media WHERE key=?1")?
                .exists([&old])?;
            if moved {
                tx.execute("DELETE FROM media WHERE key=?1", [&new])?;
            }
        }
        tx.execute(
            "UPDATE media SET key=?2, path=?3 WHERE key=?1",
            params![old, new, to],
        )?;
    }
    tx.commit()?;
    Ok(())
}
