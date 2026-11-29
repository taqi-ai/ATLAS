// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Proposes a tidier folder structure. Produces a plan; moves nothing.

use crate::classify::{Category, Kind};
use crate::dates::{self, DateSource};
use crate::media::{self, Com, Info};
use crate::plan::Plan;
use crate::protect::{Guard, Level};
use crate::scan::{self, Options};
use crate::tree::Tree;
use crate::util::{self, extension_of, file_name_of, path_key, safe_component, Cancel};
use crate::winfs;
use anyhow::{bail, Result};
use chrono::Datelike;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Content {
    Movie,
    Episode,
    Music,
    Photo,
    Screenshot,
    Video,
    Document,
    Archive,
    Installer,
    DiskImage,
    Audio,
    Other,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub content: Content,
    /// Folder below the destination, for example `Photos/{year}/{month}`.
    pub folder: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub rules: Vec<Rule>,
    /// Optional new file name without extension, for example `{date} {name}`.
    #[serde(default)]
    pub file_name: String,
}

pub const TOKENS: &[&str] = &[
    "year", "month", "monthName", "day", "date", "title", "series", "season", "artist", "album",
    "category", "kind", "extension", "name",
];

pub fn presets() -> Vec<Template> {
    use Content::*;
    let make = |id: &str, name: &str, description: &str, rules: &[(Content, &str)]| Template {
        id: id.into(),
        name: name.into(),
        description: description.into(),
        file_name: String::new(),
        rules: rules
            .iter()
            .map(|&(content, f)| Rule {
                content,
                folder: f.into(),
            })
            .collect(),
    };
    vec![
        make(
            "downloads",
            "Tidy Downloads",
            "Sorts loose files into a folder for each type.",
            &[
                (Movie, "Videos"),
                (Episode, "Videos"),
                (Video, "Videos"),
                (Photo, "Images"),
                (Screenshot, "Images/Screenshots"),
                (Music, "Audio"),
                (Audio, "Audio"),
                (Document, "Documents/{category}"),
                (Archive, "Archives"),
                (Installer, "Installers"),
                (DiskImage, "Disk images"),
            ],
        ),
        make(
            "everything",
            "Personal files",
            "Sorts media by date and name, and documents by type and year.",
            &[
                (Movie, "Movies/{title} ({year})"),
                (Episode, "TV Shows/{series}/Season {season}"),
                (Music, "Music/{artist}/{album}"),
                (Photo, "Photos/{year}/{monthName}"),
                (Screenshot, "Photos/Screenshots/{year}"),
                (Video, "Videos/{year}"),
                (Document, "Documents/{category}/{year}"),
                (Archive, "Archives/{year}"),
                (Installer, "Installers"),
            ],
        ),
        make(
            "documents",
            "Documents",
            "Documents by type and year.",
            &[(Document, "Documents/{category}/{year}")],
        ),
        make(
            "photos",
            "Photos",
            "Photos by the year and month they were taken.",
            &[
                (Photo, "Photos/{year}/{monthName}"),
                (Screenshot, "Photos/Screenshots/{year}"),
            ],
        ),
        make(
            "videos",
            "Videos",
            "Home videos by year.",
            &[(Video, "Videos/{year}")],
        ),
        make(
            "movies",
            "Movies and TV",
            "Movies by title, episodes by series and season.",
            &[
                (Movie, "Movies/{title} ({year})"),
                (Episode, "TV Shows/{series}/Season {season}"),
            ],
        ),
        make(
            "music",
            "Music",
            "Songs by artist and album, read from their tags.",
            &[(Music, "Music/{artist}/{album}")],
        ),
        make(
            "archives",
            "Archives",
            "Compressed files by year.",
            &[(Archive, "Archives/{year}")],
        ),
        make(
            "installers",
            "Installers",
            "Setup programs in one place.",
            &[(Installer, "Installers")],
        ),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Request {
    pub sources: Vec<String>,
    pub destination: String,
    pub template: Template,
    pub include_subfolders: bool,
    /// Leave files that already sit in a meaningfully named folder.
    pub keep_organised: bool,
    pub exclude: Vec<String>,
}

impl Default for Request {
    fn default() -> Self {
        Request {
            sources: vec![],
            destination: String::new(),
            template: presets().remove(0),
            include_subfolders: true,
            keep_organised: true,
            exclude: vec![],
        }
    }
}

/// Folder names that say nothing about their contents.
pub fn is_generic_folder(name: &str) -> bool {
    let n: String = name
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    let trimmed = n.trim_end_matches(|c: char| c.is_ascii_digit());
    const GENERIC: &[&str] = &[
        "", "downloads", "download", "desktop", "newfolder", "dcim", "camera", "cameraroll",
        "apple", "andro", "canon", "nikon", "nikond", "msdcf", "whatsapp", "whatsappimages",
        "whatsappvideo", "whatsappmedia", "whatsappdocuments", "sent", "received", "misc",
        "miscellaneous", "temp", "tmp", "unsorted", "stuff", "files", "data", "backup",
        "phonebackup", "phone", "mobile", "documents", "pictures", "photos", "images", "videos",
        "music", "media", "copy", "all", "other", "sdcard", "internalstorage", "bluetooth",
        "telegram",
    ];
    // "100APPLE", "New folder (2)", "Backup 2024".
    let without_leading = trimmed.trim_start_matches(|c: char| c.is_ascii_digit());
    GENERIC.contains(&without_leading)
}

const SKIP_NAMES: &[&str] = &["desktop.ini", "thumbs.db", ".ds_store", "folder.jpg"];
const SKIP_EXTENSIONS: &[&str] = &["lnk", "url", "crdownload", "part", "tmp", "download", "partial"];
const SIDECARS: &[&str] = &["srt", "ass", "ssa", "sub", "idx", "vtt", "xmp", "aae", "thm"];

#[derive(Debug, Clone)]
pub struct Named {
    pub title: String,
    pub year: Option<i32>,
    pub season: Option<u32>,
    pub quality_tags: bool,
}

const QUALITY: &[&str] = &[
    "480p", "720p", "1080p", "2160p", "4k", "bluray", "brrip", "bdrip", "webrip", "web", "webdl",
    "hdtv", "dvdrip", "hdrip", "x264", "x265", "h264", "h265", "hevc", "aac", "10bit",
];

fn words(stem: &str) -> Vec<String> {
    stem.split(['.', '_', ' ', '(', ')', '[', ']', '{', '}'])
        .filter(|w| !w.is_empty() && *w != "-")
        .map(String::from)
        .collect()
}

fn title_case(parts: &[String]) -> String {
    let joined = parts.join(" ");
    let joined = joined.trim_matches(|c: char| c == '-' || c == ' ');
    if joined.chars().any(|c| c.is_uppercase()) {
        return joined.to_string();
    }
    joined
        .split(' ')
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `Series.Name.S02E05` or `Series Name 2x05`.
pub fn parse_episode(stem: &str) -> Option<Named> {
    let w = words(stem);
    for (i, token) in w.iter().enumerate() {
        let t = token.to_ascii_lowercase();
        let season = (|| {
            if let Some(rest) = t.strip_prefix('s') {
                let (s, e) = rest.split_once('e')?;
                let e: String = e.chars().take_while(|c| c.is_ascii_digit()).collect();
                if (1..=2).contains(&s.len()) && !e.is_empty() {
                    return s.parse::<u32>().ok();
                }
            }
            let (s, e) = t.split_once('x')?;
            if (1..=2).contains(&s.len()) && e.len() == 2 && e.parse::<u32>().is_ok() {
                return s.parse::<u32>().ok();
            }
            None
        })();
        if let Some(season) = season {
            if i == 0 {
                return None;
            }
            return Some(Named {
                title: title_case(&w[..i]),
                year: None,
                season: Some(season),
                quality_tags: false,
            });
        }
    }
    None
}

/// `The.Title.2019.1080p.BluRay` or `The Title (2019)`.
pub fn parse_movie(stem: &str) -> Option<Named> {
    let w = words(stem);
    let max = chrono::Utc::now().year() + 1;
    let year_at = w.iter().enumerate().rev().find_map(|(i, t)| {
        let y: i32 = t.parse().ok()?;
        (i > 0 && t.len() == 4 && (1920..=max).contains(&y)).then_some((i, y))
    });
    let quality = w.iter().any(|t| {
        let t = t.to_ascii_lowercase().replace('-', "");
        QUALITY.contains(&t.as_str())
    });
    let (i, year) = year_at?;
    // "IMG 2019" or "VID 20190101" are camera names, not films.
    let first = w[0].to_ascii_lowercase();
    if matches!(first.as_str(), "img" | "vid" | "mov" | "dsc" | "pxl" | "video" | "screen") {
        return None;
    }
    Some(Named {
        title: title_case(&w[..i]),
        year: Some(year),
        season: None,
        quality_tags: quality,
    })
}

fn document_category(name: &str, ext: &str) -> &'static str {
    let n = name.to_lowercase();
    if ["invoice", "receipt", "bill ", "statement"]
        .iter()
        .any(|k| n.contains(k))
    {
        return "Invoices and statements";
    }
    if n.contains("resume") || n.starts_with("cv ") || n.contains(" cv") || n.contains("_cv") {
        return "Resumes";
    }
    match ext {
        "pdf" => "PDFs",
        "doc" | "docx" | "odt" | "rtf" | "pages" => "Text documents",
        "xls" | "xlsx" | "ods" | "csv" | "numbers" => "Spreadsheets",
        "ppt" | "pptx" | "odp" | "key" => "Presentations",
        "epub" | "mobi" => "E-books",
        _ => "Notes",
    }
}

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];

struct Decision {
    content: Content,
    tokens: HashMap<&'static str, String>,
    confidence: f32,
    reason: String,
}

fn date_tokens(tokens: &mut HashMap<&'static str, String>, wall: i64) {
    let d = dates::from_wall(wall);
    tokens.insert("year", format!("{:04}", d.year()));
    tokens.insert("month", format!("{:02}", d.month()));
    tokens.insert(
        "monthName",
        format!("{:02} {}", d.month(), MONTHS[d.month0() as usize]),
    );
    tokens.insert("day", format!("{:02}", d.day()));
    tokens.insert("date", d.format("%Y-%m-%d").to_string());
}

fn decide(path: &str, kind: Kind, attributes: u32, modified: i64) -> Decision {
    let name = file_name_of(path);
    let ext = extension_of(&name);
    let stem = if ext.is_empty() {
        name.as_str()
    } else {
        &name[..name.len() - ext.len() - 1]
    };
    let lower = name.to_lowercase();
    let mut tokens: HashMap<&'static str, String> = HashMap::new();
    tokens.insert("name", stem.to_string());
    tokens.insert("extension", ext.to_uppercase());
    tokens.insert("kind", kind.label().to_string());
    let info = || -> Info { media::read_info(Path::new(path), kind, attributes, modified) };
    let (content, confidence, reason) = match kind {
        Kind::Image => {
            let info = info();
            if let Some(t) = info.taken {
                date_tokens(&mut tokens, t);
            }
            if lower.contains("screenshot") || lower.starts_with("screen shot") {
                (Content::Screenshot, 0.9, "Named as a screenshot".to_string())
            } else {
                (
                    Content::Photo,
                    info.taken_source.confidence(),
                    format!("Photo, {}", info.taken_source.describe()),
                )
            }
        }
        Kind::Video => {
            if let Some(e) = parse_episode(stem) {
                tokens.insert("series", e.title);
                tokens.insert("season", format!("{:02}", e.season.unwrap_or(1)));
                (Content::Episode, 0.92, "Episode number in the name".to_string())
            } else {
                let info = info();
                let long = info.duration_ms > 45 * 60 * 1000;
                match parse_movie(stem) {
                    Some(m) if m.quality_tags || long => {
                        tokens.insert("title", m.title);
                        tokens.insert("year", m.year.unwrap_or_default().to_string());
                        let c = if m.quality_tags { 0.9 } else { 0.75 };
                        (Content::Movie, c, "Title and release year in the name".to_string())
                    }
                    _ => {
                        if let Some(t) = info.taken {
                            date_tokens(&mut tokens, t);
                        }
                        // A long video with no camera date may be a film.
                        let doubtful = long && info.taken_source < DateSource::Container;
                        (
                            Content::Video,
                            if doubtful {
                                0.4
                            } else {
                                info.taken_source.confidence()
                            },
                            format!("Video, {}", info.taken_source.describe()),
                        )
                    }
                }
            }
        }
        Kind::Audio => {
            let info = info();
            if !info.artist.is_empty() && !info.album.is_empty() {
                tokens.insert("artist", info.artist);
                tokens.insert("album", info.album);
                (Content::Music, 0.95, "Artist and album tags".to_string())
            } else if !info.artist.is_empty() {
                tokens.insert("artist", info.artist);
                (Content::Music, 0.5, "Has an artist tag but no album".to_string())
            } else {
                if let Some(t) = info.taken {
                    date_tokens(&mut tokens, t);
                }
                (Content::Audio, 0.55, "Audio without music tags".to_string())
            }
        }
        _ => {
            date_tokens(&mut tokens, dates::utc_to_wall(modified));
            match kind {
                Kind::Document => {
                    tokens.insert("category", document_category(&name, &ext).to_string());
                    (
                        Content::Document,
                        0.85,
                        format!("{} document, year last changed", ext.to_uppercase()),
                    )
                }
                Kind::Archive => (Content::Archive, 0.85, "Compressed file".to_string()),
                Kind::Installer => (Content::Installer, 0.9, "Setup package".to_string()),
                Kind::DiskImage => (
                    Content::DiskImage,
                    0.6,
                    "Disk image. A virtual machine may depend on it".to_string(),
                ),
                Kind::Application
                    if ext == "exe"
                        && ["setup", "install"].iter().any(|k| lower.contains(k)) =>
                {
                    (Content::Installer, 0.75, "Named as a setup program".to_string())
                }
                Kind::Application => (Content::Other, 0.2, "A program or script".to_string()),
                _ => (Content::Other, 0.2, "Type not recognised".to_string()),
            }
        }
    };
    Decision {
        content,
        tokens,
        confidence,
        reason,
    }
}

/// Fill a pattern. Returns the missing token if one has no value.
pub fn render(pattern: &str, tokens: &HashMap<&str, String>) -> Result<PathBuf, String> {
    let mut out = PathBuf::new();
    for segment in pattern.split(['/', '\\']).filter(|s| !s.trim().is_empty()) {
        let mut rendered = String::new();
        let mut rest = segment;
        while let Some(open) = rest.find('{') {
            rendered.push_str(&rest[..open]);
            let Some(close) = rest[open..].find('}') else {
                return Err(format!("Unfinished {{ in {segment}"));
            };
            let token = &rest[open + 1..open + close];
            match tokens.get(token).filter(|v| !v.trim().is_empty()) {
                Some(v) => rendered.push_str(v),
                None => return Err(token.to_string()),
            }
            rest = &rest[open + close + 1..];
        }
        rendered.push_str(rest);
        let safe = safe_component(&rendered);
        if safe.is_empty() {
            return Err(segment.to_string());
        }
        out.push(safe);
    }
    Ok(out)
}

pub fn validate_template(t: &Template) -> Result<()> {
    if t.rules.is_empty() {
        bail!("A template needs at least one rule");
    }
    let sample: HashMap<&str, String> = TOKENS.iter().map(|&k| (k, "x".to_string())).collect();
    for r in &t.rules {
        if r.folder.contains(':') || r.folder.split(['/', '\\']).any(|s| s.trim() == "..") {
            bail!("Folder patterns are relative to the destination: {}", r.folder);
        }
        if let Err(missing) = render(&r.folder, &sample) {
            bail!("Unknown placeholder {{{missing}}} in {}", r.folder);
        }
    }
    if !t.file_name.is_empty() {
        if t.file_name.contains(['/', '\\']) {
            bail!("The file name pattern cannot contain folders");
        }
        if let Err(missing) = render(&t.file_name, &sample) {
            bail!("Unknown placeholder {{{missing}}} in the file name");
        }
    }
    Ok(())
}

/// One file found in a source folder that may be organised.
pub struct Candidate {
    pub path: String,
    pub size: u64,
    pub modified: i64,
    pub kind: Kind,
    pub attributes: u32,
    /// Folder names between the source and the file.
    pub folders: Vec<String>,
    pub source: String,
}

/// List the files under the sources that may be moved. Files that must stay are
/// recorded in the plan with the reason.
pub fn candidates(
    sources: &[String],
    include_subfolders: bool,
    exclude: &[String],
    guard: &Guard,
    opts: &Options,
    cancel: &Cancel,
    plan: &mut Plan,
    on_progress: &mut dyn FnMut(&str),
) -> Result<Vec<Candidate>> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let now = util::now_unix();
    for source in sources {
        let v = guard.check(source);
        if v.level != Level::Open {
            plan.leave(source, &format!("Protected: {}", v.reason));
            continue;
        }
        let tree: Tree = scan::scan(source, opts, cancel, |p| on_progress(&p.current))?;
        cancel.check()?;
        for s in &tree.meta.coverage.examples {
            plan.leave(&s.path, &s.reason);
        }
        let mut stack = vec![(0u32, Vec::<String>::new())];
        while let Some((dir, folders)) = stack.pop() {
            for id in tree.children(dir) {
                let n = &tree.nodes[id as usize];
                let path = tree.path(id);
                if exclude.iter().any(|e| util::is_within(&path, e)) {
                    plan.leave(&path, "You chose to leave this untouched");
                    continue;
                }
                if n.flags & crate::tree::FLAG_LINK != 0 {
                    continue;
                }
                if n.is_dir() {
                    if !include_subfolders {
                        continue;
                    }
                    let hidden = n.attributes & (winfs::ATTR_HIDDEN | winfs::ATTR_SYSTEM) != 0;
                    let v = guard.check(&path);
                    if v.level != Level::Open {
                        plan.leave(&path, &format!("Protected: {}", v.reason));
                    } else if hidden || n.name.starts_with('.') {
                        plan.leave(&path, "Hidden folder");
                    } else if n.category() == Category::Temporary {
                        plan.leave(&path, "Temporary or cache folder");
                    } else {
                        let mut f = folders.clone();
                        f.push(n.name.to_string());
                        stack.push((id, f));
                    }
                    continue;
                }
                let lower = n.name.to_lowercase();
                let ext = extension_of(&lower);
                let skip = if n.attributes & (winfs::ATTR_HIDDEN | winfs::ATTR_SYSTEM) != 0 {
                    Some("Hidden or system file")
                } else if SKIP_NAMES.contains(&lower.as_str()) && lower != "folder.jpg" {
                    Some("Folder settings file")
                } else if SKIP_EXTENSIONS.contains(&ext.as_str()) {
                    Some("Shortcut or unfinished download")
                } else if lower.starts_with("~$") {
                    Some("Open document lock file")
                } else if winfs::is_cloud_only(n.attributes) {
                    Some("Stored in the cloud only")
                } else if now - n.modified < 120 {
                    Some("Changed moments ago. It may still be in use")
                } else {
                    None
                };
                if let Some(why) = skip {
                    plan.leave(&path, why);
                    continue;
                }
                if !seen.insert(path_key(&path)) {
                    continue;
                }
                out.push(Candidate {
                    size: n.size,
                    modified: n.modified,
                    kind: n.kind(),
                    attributes: n.attributes,
                    folders: folders.clone(),
                    source: tree.meta.root.clone(),
                    path,
                });
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(out)
}

fn stem_key(path: &str) -> (String, String) {
    let key = path_key(path);
    let (dir, name) = key.rsplit_once('\\').unwrap_or(("", &key));
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
    (dir.to_string(), stem.to_string())
}

/// Index of the file each sidecar (subtitle, edit file) travels with.
pub fn companions(files: &[Candidate]) -> HashMap<usize, usize> {
    let mut primary: HashMap<(String, String), usize> = HashMap::new();
    for (i, f) in files.iter().enumerate() {
        if matches!(f.kind, Kind::Image | Kind::Video) && extension_of(&f.path) != "thm" {
            let e = primary.entry(stem_key(&f.path)).or_insert(i);
            // For a live photo the still picture leads.
            if f.kind == Kind::Image {
                *e = i;
            }
        }
    }
    let mut out = HashMap::new();
    for (i, f) in files.iter().enumerate() {
        let ext = extension_of(&f.path);
        let (dir, mut stem) = stem_key(&f.path);
        let sidecar = SIDECARS.contains(&ext.as_str());
        // `Film.en.srt` belongs to `Film.mkv`.
        if sidecar && !primary.contains_key(&(dir.clone(), stem.clone())) {
            if let Some((s, lang)) = stem.rsplit_once('.') {
                if lang.len() <= 3 {
                    stem = s.to_string();
                }
            }
        }
        if let Some(&p) = primary.get(&(dir, stem)) {
            let live_video = f.kind == Kind::Video
                && files[p].kind == Kind::Image
                && matches!(ext.as_str(), "mov" | "mp4")
                && f.size < 20 * 1024 * 1024;
            if p != i && (sidecar || live_video) {
                out.insert(i, p);
            }
        }
    }
    out
}

pub fn build_plan(
    req: &Request,
    guard: &Guard,
    opts: &Options,
    cancel: &Cancel,
    mut on_progress: impl FnMut(&str),
) -> Result<Plan> {
    validate_template(&req.template)?;
    if req.sources.is_empty() {
        bail!("Choose at least one folder to organise");
    }
    if !Path::new(&req.destination).is_absolute() {
        bail!("Choose a destination folder");
    }
    let v = guard.check(&req.destination);
    if v.level != Level::Open {
        bail!("The destination is protected: {}", v.reason);
    }
    let mut plan = Plan::new(&req.template.name, "organise", &req.destination);
    let files = candidates(
        &req.sources,
        req.include_subfolders,
        &req.exclude,
        guard,
        opts,
        cancel,
        &mut plan,
        &mut on_progress,
    )?;
    let sidecars = companions(&files);
    let rules: HashMap<Content, &str> = req
        .template
        .rules
        .iter()
        .map(|r| (r.content, r.folder.as_str()))
        .collect();
    let _com = Com::init();
    let mut placed: HashMap<usize, (PathBuf, f32, String)> = HashMap::new();
    for (i, f) in files.iter().enumerate() {
        cancel.check()?;
        if sidecars.contains_key(&i) {
            continue;
        }
        if req.keep_organised {
            if let Some(folder) = f.folders.iter().find(|n| !is_generic_folder(n)) {
                plan.leave(&f.path, &format!("Already organised in the folder \"{folder}\""));
                continue;
            }
        }
        if i % 25 == 0 {
            on_progress(&f.path);
        }
        let d = decide(&f.path, f.kind, f.attributes, f.modified);
        let Some(pattern) = rules.get(&d.content) else {
            plan.leave(&f.path, "This template has no rule for this type of file");
            continue;
        };
        let name = file_name_of(&f.path);
        let ext = extension_of(&name);
        let (folder, mut confidence, mut reason) = match render(pattern, &d.tokens) {
            Ok(p) => (p, d.confidence, d.reason),
            Err(missing) => (
                PathBuf::from("Needs review"),
                0.2,
                format!("{}. The {missing} is unknown", d.reason),
            ),
        };
        let mut new_name = name.clone();
        if !req.template.file_name.is_empty() {
            match render(&req.template.file_name, &d.tokens) {
                Ok(p) => {
                    let base = p.to_string_lossy();
                    // Renaming twice must not repeat the added text.
                    let already = d.tokens["name"].starts_with(base.as_ref())
                        || d.tokens
                            .get("date")
                            .is_some_and(|dt| d.tokens["name"].starts_with(dt.as_str()));
                    if !already {
                        new_name = if ext.is_empty() {
                            base.into_owned()
                        } else {
                            format!("{base}.{}", &name[name.len() - ext.len()..])
                        };
                    }
                }
                Err(missing) => {
                    confidence = confidence.min(0.4);
                    reason = format!("{reason}. Not renamed: the {missing} is unknown");
                }
            }
        }
        let dest = Path::new(&req.destination).join(&folder).join(&new_name);
        let dest = dest.to_string_lossy().into_owned();
        placed.insert(i, (PathBuf::from(&dest), confidence, folder.to_string_lossy().into_owned()));
        plan.push(
            f.path.clone(),
            dest,
            f.size,
            f.modified,
            confidence,
            folder.to_string_lossy().into_owned(),
            reason,
        );
    }
    let mut keys: Vec<_> = sidecars.iter().collect();
    keys.sort();
    for (&i, &p) in keys {
        let f = &files[i];
        match placed.get(&p) {
            Some((dest, confidence, group)) => {
                let primary_stem = dest.file_stem().unwrap_or_default().to_string_lossy();
                let name = file_name_of(&f.path);
                let old_stem = stem_key(&files[p].path).1;
                // Keep a language suffix such as `.en.srt`.
                let suffix = if name.to_lowercase().starts_with(&old_stem) {
                    name.chars().skip(old_stem.chars().count()).collect::<String>()
                } else {
                    format!(".{}", extension_of(&name))
                };
                let target = dest.with_file_name(format!("{primary_stem}{suffix}"));
                plan.push(
                    f.path.clone(),
                    target.to_string_lossy().into_owned(),
                    f.size,
                    f.modified,
                    *confidence,
                    group.clone(),
                    format!("Travels with {}", file_name_of(&files[p].path)),
                );
            }
            None => plan.leave(&f.path, "Stays with the file it belongs to"),
        }
    }
    plan.validate(guard);
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn names_are_parsed() {
        let e = parse_episode("the.expanse.S03E07.1080p").unwrap();
        assert_eq!((e.title.as_str(), e.season), ("The Expanse", Some(3)));
        let m = parse_movie("Blade.Runner.2049.2017.2160p.BluRay").unwrap();
        assert_eq!((m.title.as_str(), m.year), ("Blade Runner 2049", Some(2017)));
        assert!(parse_movie("VID 2019 clip").is_none());
        assert!(parse_episode("holiday video").is_none());
        assert!(is_generic_folder("100APPLE"));
        assert!(is_generic_folder("New folder (2)"));
        assert!(!is_generic_folder("Saira Mehndi"));
    }

    #[test]
    fn patterns_cannot_escape_the_destination() {
        let mut t = presets().remove(0);
        t.rules[0].folder = r"..\outside".into();
        assert!(validate_template(&t).is_err());
        t.rules[0].folder = "{nonsense}".into();
        assert!(validate_template(&t).is_err());
        let tokens = HashMap::from([("artist", "AC/DC: Live".to_string())]);
        assert_eq!(
            render("Music/{artist}", &tokens).unwrap(),
            PathBuf::from("Music").join("AC DC Live")
        );
    }

    #[test]
    fn downloads_plan_keeps_organised_folders() {
        let d = crate::util::test_dir();
        let base = d.path().to_string_lossy().into_owned();
        let src = d.path().join("Downloads");
        fs::create_dir_all(src.join("Tax 2024")).unwrap();
        let files = [
            "report.pdf",
            "tool-setup.exe",
            "photos.zip",
            "Tax 2024/form.pdf",
            "film.2019.1080p.mkv",
            "film.2019.1080p.en.srt",
            "half.crdownload",
        ];
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(86_400);
        for f in files {
            let p = src.join(f);
            fs::write(&p, f).unwrap();
            fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(old)
                .unwrap();
        }
        let guard = Guard::new(&[], &[base.clone()], None);
        let req = Request {
            sources: vec![src.to_string_lossy().into_owned()],
            destination: d.path().join("Sorted").to_string_lossy().into_owned(),
            ..Default::default()
        };
        let plan = build_plan(&req, &guard, &Options::default(), &Cancel::new(), |_| {}).unwrap();
        let dest_of = |name: &str| {
            plan.items
                .iter()
                .find(|i| i.source.ends_with(name))
                .map(|i| i.dest.clone())
        };
        assert!(dest_of("report.pdf").unwrap().ends_with(r"Documents\PDFs\report.pdf"));
        assert!(dest_of("tool-setup.exe").unwrap().ends_with(r"Installers\tool-setup.exe"));
        assert!(dest_of("film.2019.1080p.en.srt")
            .unwrap()
            .ends_with(r"Videos\film.2019.1080p.en.srt"));
        assert!(dest_of(r"Tax 2024\form.pdf").is_none());
        assert!(dest_of("half.crdownload").is_none());
        assert!(src.join("report.pdf").exists(), "planning moves nothing");
    }
}
