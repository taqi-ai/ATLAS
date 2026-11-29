// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Grouping photos and videos into the user's events and sub-events.
//!
//! Event names come only from the user or from folder and file names. Nothing
//! here looks at faces or guesses who is in a picture. When the evidence is
//! weak or points two ways, the file goes to review.

use crate::classify::Kind;
use crate::dates::{self, DateSource};
use crate::media::{self, Com, Info};
use crate::organize::{self, is_generic_folder, Candidate};
use crate::plan::Plan;
use crate::protect::{Guard, Level};
use crate::scan::Options;
use crate::util::{self, file_name_of, safe_component, Cancel};
use anyhow::{bail, Result};
use chrono::{NaiveDate, Timelike};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

pub const MISC: &str = "Miscellaneous";
/// The longest event for which a capture date alone is taken as proof.
const LONGEST_SURE_DAYS: i64 = 8;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct SubEvent {
    pub name: String,
    /// Extra spellings that identify this part, besides its name.
    pub keywords: Vec<String>,
    /// `YYYY-MM-DD`, or empty.
    pub date: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Event {
    pub name: String,
    pub category: String,
    pub date_from: String,
    pub date_to: String,
    /// Other names the files use for this event.
    pub keywords: Vec<String>,
    pub sub_events: Vec<SubEvent>,
    /// Folders whose contents belong to this event unless they say otherwise.
    pub known_folders: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Request {
    pub events: Vec<Event>,
    pub sources: Vec<String>,
    pub destination: String,
    /// Files and folders that must stay where they are.
    pub untouched: Vec<String>,
}

/// Words that describe a kind of occasion or a kind of file. On their own they
/// never tell two events apart.
const GENERIC: &[&str] = &[
    "wedding", "weddings", "shaadi", "shadi", "marriage", "birthday", "bday", "party", "trip",
    "tour", "holiday", "vacation", "event", "events", "function", "ceremony", "celebration",
    "anniversary", "graduation", "photo", "photos", "pic", "pics", "picture", "pictures",
    "image", "images", "img", "video", "videos", "vid", "clip", "clips", "movie", "photography",
    "family", "the", "of", "and", "for", "our", "my", "new", "day", "night", "s",
];

pub(crate) const OCCASIONS: &[&str] = &[
    "wedding", "weddings", "shaadi", "shadi", "marriage", "birthday", "bday", "anniversary",
    "graduation", "trip", "tour", "holiday", "vacation",
];

/// Spellings of common wedding functions and other sub-events.
pub(crate) const SYNONYMS: &[&[&str]] = &[
    &["mehndi", "mehendi", "mehandi", "mehndee", "henna"],
    &["baraat", "barat", "baarat", "baraath"],
    &["walima", "valima", "waleema", "reception"],
    &["nikah", "nikkah", "nikaah"],
    &["haldi", "mayun", "mayon", "ubtan"],
    &["sangeet", "dholki", "dholak"],
    &["engagement", "mangni", "ring"],
    &["rukhsati", "vidai", "bidaai"],
    &["teaser", "trailer", "highlight", "highlights"],
];

/// Lower-case words of a name. Splits `SairaWedding_Mehndi-01` correctly.
pub fn tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in s.chars() {
        if c.is_alphabetic() {
            if c.is_uppercase() && prev_lower && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = c.is_lowercase();
            cur.extend(c.to_lowercase());
        } else {
            prev_lower = false;
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub(crate) fn is_distinctive(t: &str) -> bool {
    t.chars().count() >= 3 && !GENERIC.contains(&t) && !SYNONYMS.iter().any(|g| g.contains(&t))
}

struct Matcher {
    name: String,
    folder: String,
    /// Each entry is one phrase; all its words must be present.
    phrases: Vec<Vec<String>>,
    /// Words such as "wedding" that say what kind of event this is.
    occasion: Vec<String>,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    subs: Vec<SubMatcher>,
    known: Vec<String>,
}

struct SubMatcher {
    folder: String,
    phrases: Vec<Vec<String>>,
    date: Option<NaiveDate>,
}

pub fn parse_date(s: &str) -> Result<Option<NaiveDate>> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .map(Some)
        .map_err(|_| anyhow::anyhow!("\"{s}\" is not a date. Use year-month-day, such as 2023-10-14"))
}

fn prepare(events: &[Event]) -> Result<Vec<Matcher>> {
    if events.is_empty() {
        bail!("Add at least one event");
    }
    let mut out = Vec::new();
    let mut names = HashSet::new();
    for e in events {
        let folder = safe_component(&e.name);
        if folder.is_empty() {
            bail!("Every event needs a name");
        }
        if !names.insert(folder.to_lowercase()) {
            bail!("Two events are called \"{}\"", e.name);
        }
        let mut phrases = Vec::new();
        let distinctive: Vec<String> = tokens(&e.name)
            .into_iter()
            .filter(|t| is_distinctive(t))
            .collect();
        if !distinctive.is_empty() {
            phrases.push(distinctive);
        } else if tokens(&e.name).len() > 1 {
            phrases.push(tokens(&e.name));
        }
        for k in &e.keywords {
            let t = tokens(k);
            // A generic keyword would claim every other event's files.
            if t.iter().any(|t| is_distinctive(t)) {
                phrases.push(t);
            }
        }
        let from = parse_date(&e.date_from)?;
        let mut to = parse_date(&e.date_to)?;
        let mut subs = Vec::new();
        for s in &e.sub_events {
            let sub_folder = safe_component(&s.name);
            if sub_folder.is_empty() {
                bail!("A part of \"{}\" has no name", e.name);
            }
            let mut sp: Vec<Vec<String>> = Vec::new();
            for text in std::iter::once(&s.name).chain(&s.keywords) {
                let t = tokens(text);
                if t.is_empty() {
                    continue;
                }
                for group in SYNONYMS {
                    if t.iter().any(|w| group.contains(&w.as_str())) {
                        sp.extend(group.iter().map(|g| vec![g.to_string()]));
                    }
                }
                // "Wedding Videos" is recognised by file type, not by words.
                if t.iter().any(|w| !GENERIC.contains(&w.as_str())) {
                    sp.push(t);
                }
            }
            subs.push(SubMatcher {
                folder: sub_folder,
                phrases: sp,
                date: parse_date(&s.date)?,
            });
        }
        let sub_dates: Vec<NaiveDate> = subs.iter().filter_map(|s| s.date).collect();
        let from = from.or_else(|| sub_dates.iter().min().copied());
        to = to
            .or_else(|| sub_dates.iter().max().copied())
            .or(from);
        if let (Some(a), Some(b)) = (from, to) {
            if b < a {
                bail!("\"{}\" ends before it starts", e.name);
            }
        }
        let occasion = tokens(&e.name)
            .into_iter()
            .chain(tokens(&e.category))
            .filter(|t| OCCASIONS.contains(&t.as_str()))
            .collect();
        out.push(Matcher {
            name: e.name.trim().to_string(),
            folder,
            phrases,
            occasion,
            from,
            to,
            subs,
            known: e.known_folders.clone(),
        });
    }
    Ok(out)
}

fn has_phrase(words: &HashSet<String>, joined: &str, phrases: &[Vec<String>]) -> bool {
    phrases.iter().any(|p| {
        p.iter().all(|w| {
            words.contains(w)
                // "sairawedding" written as one word.
                || (w.chars().count() >= 5 && joined.contains(w.as_str()))
        })
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Assignment {
    pub event: Option<String>,
    pub sub_event: String,
    pub confidence: f32,
    pub evidence: Vec<String>,
    /// Events that remain possible when the choice is unclear.
    pub also_possible: Vec<String>,
}

/// What is known about one file.
pub struct Evidence<'a> {
    pub path: &'a str,
    /// Folder names below the scanned source, outermost first.
    pub folders: Vec<String>,
    pub is_video: bool,
    pub taken: Option<i64>,
    pub taken_source: DateSource,
}

/// The calendar day a picture belongs to. Functions run past midnight, so the
/// early hours count towards the evening before.
fn event_day(wall: i64, source: DateSource) -> NaiveDate {
    let d = dates::from_wall(wall);
    let timed = source >= DateSource::Container;
    if timed && d.hour() < 5 {
        d.date().pred_opt().unwrap_or(d.date())
    } else {
        d.date()
    }
}

fn assign_one(matchers: &[Matcher], ev: &Evidence) -> Assignment {
    let name = file_name_of(ev.path);
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(&name);
    // The nearest name is the most specific, so look from the file outwards.
    let mut layers: Vec<(String, HashSet<String>, String)> = Vec::new();
    for text in std::iter::once(stem).chain(ev.folders.iter().rev().map(String::as_str)) {
        let t = tokens(text);
        let joined = t.concat();
        layers.push((text.to_string(), t.into_iter().collect(), joined));
    }

    // 1. Which events do the names mention?
    let mut named: Vec<(usize, String)> = Vec::new();
    for (i, m) in matchers.iter().enumerate() {
        if let Some(layer) = layers
            .iter()
            .find(|(_, w, j)| has_phrase(w, j, &m.phrases))
        {
            named.push((i, format!("\"{}\" mentions {}", layer.0, m.name)));
        }
    }
    let known: Vec<usize> = matchers
        .iter()
        .enumerate()
        .filter(|(_, m)| m.known.iter().any(|k| util::is_within(ev.path, k)))
        .map(|(i, _)| i)
        .collect();

    // 2. Which events cover the date?
    let day = ev.taken.map(|t| event_day(t, ev.taken_source));
    let trusted = ev.taken_source >= DateSource::FileName;
    let covers = |m: &Matcher, pad: i64| -> bool {
        let (Some(d), Some(a), Some(b)) = (day, m.from, m.to) else {
            return false;
        };
        d >= a - chrono::Days::new(pad as u64) && d <= b + chrono::Days::new(pad as u64)
    };
    let dated: Vec<usize> = (0..matchers.len())
        .filter(|&i| covers(&matchers[i], 0))
        .collect();

    let mut out = Assignment::default();
    let names_of = |v: &[usize]| v.iter().map(|&i| matchers[i].name.clone()).collect::<Vec<_>>();
    let when = day.map(|d| {
        format!(
            "{} ({})",
            d.format("%e %b %Y").to_string().trim(),
            ev.taken_source.describe()
        )
    });

    let chosen: usize = if named.len() > 1 {
        let ids: Vec<usize> = named.iter().map(|(i, _)| *i).collect();
        out.also_possible = names_of(&ids);
        out.evidence = named.into_iter().map(|(_, e)| e).collect();
        out.evidence
            .push("Names point to more than one event".into());
        return out;
    } else if let Some((i, why)) = named.first().cloned() {
        out.evidence.push(why);
        out.confidence = 0.9;
        let m = &matchers[i];
        if let Some(w) = &when {
            if trusted && covers(m, 0) {
                out.confidence = 0.97;
                out.evidence.push(format!("Taken {w}, during the event"));
            } else if trusted && m.from.is_some() && !covers(m, 45) {
                // Perhaps an edit made later, perhaps a wrong name.
                let teaser = layers
                    .iter()
                    .any(|(_, w, _)| w.iter().any(|t| matches!(t.as_str(), "teaser" | "trailer" | "highlight" | "highlights")));
                if !teaser {
                    out.confidence = 0.65;
                    out.evidence
                        .push(format!("But it is dated {w}, well outside the event"));
                }
            }
        }
        if dated.len() == 1 && dated[0] != i && ev.taken_source >= DateSource::Container {
            out.confidence = 0.5;
            out.also_possible = names_of(&[i, dated[0]]);
            out.evidence.push(format!(
                "But its date falls in {}",
                matchers[dated[0]].name
            ));
        }
        i
    } else if known.len() == 1 {
        let i = known[0];
        out.confidence = 0.85;
        out.evidence
            .push(format!("In a folder you listed for {}", matchers[i].name));
        if dated.len() == 1 && dated[0] != i && trusted {
            out.confidence = 0.5;
            out.also_possible = names_of(&[i, dated[0]]);
            out.evidence
                .push(format!("But its date falls in {}", matchers[dated[0]].name));
        }
        i
    } else if dated.len() == 1 {
        let i = dated[0];
        let when = when.clone().unwrap_or_default();
        out.confidence = match ev.taken_source {
            DateSource::Camera => 0.8,
            DateSource::Container => 0.75,
            DateSource::FileName => 0.7,
            _ => 0.3,
        };
        // Over a long period most pictures are everyday ones, so only the day
        // of a named function counts by itself.
        let m = &matchers[i];
        let days = match (m.from, m.to) {
            (Some(a), Some(b)) => (b - a).num_days() + 1,
            _ => 0,
        };
        let function_day = m.subs.iter().any(|s| s.date.is_some() && s.date == day);
        if days > LONGEST_SURE_DAYS && !function_day {
            out.confidence = out.confidence.min(0.5);
            out.evidence.push(format!(
                "{} covers {days} days, so the date alone is not enough",
                m.name
            ));
        }
        // A receipt screenshot taken on the day is not a wedding photo.
        let lower = name.to_lowercase();
        if lower.contains("screenshot") || lower.starts_with("screen shot") {
            out.confidence = 0.3;
            out.evidence.push("It is a screenshot".into());
        }
        out.evidence
            .push(format!("Taken {when}, during {}", matchers[i].name));
        i
    } else if dated.len() > 1 {
        out.also_possible = names_of(&dated);
        out.evidence
            .push("Its date fits more than one event".into());
        return out;
    } else {
        // Near miss: a day either side, from a camera clock.
        let near: Vec<usize> = (0..matchers.len())
            .filter(|&i| covers(&matchers[i], 1))
            .collect();
        if near.len() == 1 && ev.taken_source >= DateSource::FileName {
            let i = near[0];
            out.confidence = 0.45;
            out.evidence.push(format!(
                "Dated within a day of {}",
                matchers[i].name
            ));
            i
        } else {
            // "wedding" with no name could be any of the weddings. Say so
            // rather than silently leaving the file out.
            let maybe: Vec<usize> = (0..matchers.len())
                .filter(|&i| {
                    matchers[i]
                        .occasion
                        .iter()
                        .any(|o| layers.iter().any(|(_, words, _)| words.contains(o)))
                })
                .collect();
            if !maybe.is_empty() {
                out.also_possible = names_of(&maybe);
                out.evidence
                    .push("It names the occasion but not which event".into());
            }
            return out;
        }
    };

    let m = &matchers[chosen];
    out.event = Some(m.name.clone());

    // 3. Which part of the event?
    let mut by_name: Option<(usize, String)> = None;
    for layer in &layers {
        let hits: Vec<usize> = m
            .subs
            .iter()
            .enumerate()
            .filter(|(_, s)| has_phrase(&layer.1, &layer.2, &s.phrases))
            .map(|(i, _)| i)
            .collect();
        // A teaser of the Mehndi is a teaser.
        let teaser = hits
            .iter()
            .copied()
            .find(|&i| m.subs[i].folder.to_lowercase().contains("teaser"));
        if let Some(i) = teaser.or_else(|| (hits.len() == 1).then(|| hits[0])) {
            by_name = Some((i, layer.0.clone()));
            break;
        }
        if hits.len() > 1 {
            out.evidence
                .push(format!("\"{}\" names several parts", layer.0));
            out.confidence = out.confidence.min(0.6);
            break;
        }
    }
    let by_date: Vec<usize> = m
        .subs
        .iter()
        .enumerate()
        .filter(|(_, s)| s.date.is_some() && s.date == day)
        .map(|(i, _)| i)
        .collect();

    if let Some((i, layer)) = by_name {
        out.sub_event = m.subs[i].folder.clone();
        out.evidence
            .push(format!("\"{layer}\" indicates {}", m.subs[i].folder));
        let teaser = out.sub_event.to_lowercase().contains("teaser");
        if !teaser && !by_date.is_empty() && !by_date.contains(&i) && ev.taken_source >= DateSource::Container
        {
            out.confidence = out.confidence.min(0.65);
            out.evidence.push(format!(
                "But its date is the day of {}",
                m.subs[by_date[0]].folder
            ));
        }
    } else if by_date.len() == 1 && trusted {
        let s = &m.subs[by_date[0]];
        out.sub_event = s.folder.clone();
        out.evidence
            .push(format!("Taken on the day of {}", s.folder));
    } else {
        // A part meant for a type of file, such as "Wedding Videos".
        let wanted: &[&str] = if ev.is_video {
            &["video", "videos"]
        } else {
            &["photos", "photography", "pictures"]
        };
        let by_type: Vec<&SubMatcher> = m
            .subs
            .iter()
            .filter(|s| {
                let t = tokens(&s.folder);
                s.date.is_none()
                    && t.iter().any(|w| wanted.contains(&w.as_str()))
                    && t.iter().all(|w| GENERIC.contains(&w.as_str()))
            })
            .collect();
        if by_type.len() == 1 {
            out.sub_event = by_type[0].folder.clone();
            out.evidence
                .push(format!("Filed under {} by its type", out.sub_event));
        } else if !m.subs.is_empty() {
            out.sub_event = MISC.into();
            out.evidence
                .push("Which part of the event is unknown".into());
        }
    }
    out
}

/// Assign evidence to events. Pure: reads nothing and changes nothing.
pub fn classify(events: &[Event], files: &[Evidence]) -> Result<Vec<Assignment>> {
    let m = prepare(events)?;
    Ok(files.iter().map(|f| assign_one(&m, f)).collect())
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Unmatched {
    pub path: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub plan: Plan,
    /// Media that fits several events and has no proposed destination.
    pub undecided: Vec<Unmatched>,
    pub undecided_total: u64,
    pub unrelated: u64,
}

pub fn build_plan(
    req: &Request,
    guard: &Guard,
    opts: &Options,
    cancel: &Cancel,
    mut on_progress: impl FnMut(&str),
) -> Result<Preview> {
    let matchers = prepare(&req.events)?;
    if req.sources.is_empty() {
        bail!("Choose at least one folder that holds the photos and videos");
    }
    if !Path::new(&req.destination).is_absolute() {
        bail!("Choose where the event folders should go");
    }
    let v = guard.check(&req.destination);
    if v.level != Level::Open {
        bail!("The destination is protected: {}", v.reason);
    }
    let mut plan = Plan::new("Organise events", "events", &req.destination);
    let files = organize::candidates(
        &req.sources,
        true,
        &req.untouched,
        guard,
        opts,
        cancel,
        &mut plan,
        &mut on_progress,
    )?;
    let sidecars = organize::companions(&files);
    let _com = Com::init();
    let mut preview = Preview::default();
    let mut placed: HashMap<usize, usize> = HashMap::new();
    for (i, f) in files.iter().enumerate() {
        cancel.check()?;
        if sidecars.contains_key(&i) || !matches!(f.kind, Kind::Image | Kind::Video) {
            continue;
        }
        if i % 20 == 0 {
            on_progress(&f.path);
        }
        let info: Info = media::read_info(Path::new(&f.path), f.kind, f.attributes, f.modified);
        let ev = evidence(f, &info);
        let a = assign_one(&matchers, &ev);
        let Some(event) = &a.event else {
            if a.also_possible.is_empty() {
                preview.unrelated += 1;
            } else {
                preview.undecided_total += 1;
                if preview.undecided.len() < 2000 {
                    preview.undecided.push(Unmatched {
                        path: f.path.clone(),
                        reason: format!(
                            "{}. Could be: {}",
                            a.evidence.join(". "),
                            a.also_possible.join(" or ")
                        ),
                    });
                }
            }
            continue;
        };
        let m = matchers.iter().find(|m| &m.name == event).expect("matched");
        let event_root = Path::new(&req.destination).join(&m.folder);
        // A file already inside the right event folder keeps its sub-folders
        // unless we know a better part for it.
        let in_place = util::is_within(&f.path, &event_root.to_string_lossy())
            && (a.sub_event.is_empty() || a.sub_event == MISC);
        let dir = if a.sub_event.is_empty() {
            event_root.clone()
        } else {
            event_root.join(&a.sub_event)
        };
        let dest = if in_place {
            f.path.clone()
        } else {
            dir.join(file_name_of(&f.path))
                .to_string_lossy()
                .into_owned()
        };
        let group = if a.sub_event.is_empty() {
            m.folder.clone()
        } else {
            format!("{} / {}", m.folder, a.sub_event)
        };
        placed.insert(i, plan.items.len());
        plan.push(
            f.path.clone(),
            dest,
            f.size,
            f.modified,
            a.confidence,
            group,
            a.evidence.join(". "),
        );
    }
    // Sidecars and live-photo videos go wherever their picture goes.
    let mut pairs: Vec<_> = sidecars.iter().collect();
    pairs.sort();
    for (&i, &p) in pairs {
        if let Some(&item) = placed.get(&p) {
            let lead = plan.items[item].clone();
            let f = &files[i];
            let dest = Path::new(&lead.dest).with_file_name(file_name_of(&f.path));
            plan.push(
                f.path.clone(),
                dest.to_string_lossy().into_owned(),
                f.size,
                f.modified,
                lead.confidence,
                lead.group,
                format!("Travels with {}", file_name_of(&lead.source)),
            );
        }
    }
    plan.validate(guard);
    preview.plan = plan;
    Ok(preview)
}

fn evidence<'a>(f: &'a Candidate, info: &Info) -> Evidence<'a> {
    // The chosen source folder's own name is evidence too: the user may point
    // straight at "Saira wedding".
    let mut folders = vec![file_name_of(&f.source)];
    folders.extend(f.folders.iter().cloned());
    Evidence {
        path: &f.path,
        folders,
        is_video: f.kind == Kind::Video,
        taken: info.taken,
        taken_source: info.taken_source,
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Suggestion {
    /// Taken from a folder name. Empty when only the dates group the files.
    pub name: String,
    pub from: String,
    pub to: String,
    pub count: u64,
    pub samples: Vec<String>,
}

/// Propose groups from the library: meaningful folder names first, then runs of
/// pictures taken close together. Never invents a name.
pub fn suggest(conn: &Connection) -> Result<Vec<Suggestion>> {
    let mut q = conn.prepare(
        "SELECT path, taken, taken_source FROM media WHERE event = '' ORDER BY taken",
    )?;
    let rows: Vec<(String, Option<i64>, String)> = q
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let day = |t: i64| dates::from_wall(t).format("%Y-%m-%d").to_string();
    let mut named: BTreeMap<String, Vec<(String, Option<i64>)>> = BTreeMap::new();
    let mut loose: Vec<(String, i64)> = Vec::new();
    for (path, taken, source) in rows {
        let dated = taken.filter(|_| DateSource::from_key(&source) >= DateSource::FileName);
        let folder = Path::new(&path)
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let meaningful = !is_generic_folder(&folder)
            && tokens(&folder).iter().any(|t| t.len() >= 3);
        if meaningful {
            named.entry(folder).or_default().push((path, dated));
        } else if let Some(t) = dated {
            loose.push((path, t));
        }
    }
    let mut out = Vec::new();
    for (name, files) in named {
        if files.len() < 3 {
            continue;
        }
        let dates: Vec<i64> = files.iter().filter_map(|f| f.1).collect();
        out.push(Suggestion {
            name,
            from: dates.iter().min().map(|&t| day(t)).unwrap_or_default(),
            to: dates.iter().max().map(|&t| day(t)).unwrap_or_default(),
            count: files.len() as u64,
            samples: files.iter().take(6).map(|f| f.0.clone()).collect(),
        });
    }
    // A gap of a day and a half ends a group.
    let mut start = 0;
    for i in 1..=loose.len() {
        if i == loose.len() || loose[i].1 - loose[i - 1].1 > 36 * 3600 {
            let group = &loose[start..i];
            if group.len() >= 15 {
                out.push(Suggestion {
                    name: String::new(),
                    from: day(group[0].1),
                    to: day(group[group.len() - 1].1),
                    count: group.len() as u64,
                    samples: group
                        .iter()
                        .step_by((group.len() / 6).max(1))
                        .take(6)
                        .map(|f| f.0.clone())
                        .collect(),
                });
            }
            start = i;
        }
    }
    out.sort_by(|a, b| b.count.cmp(&a.count));
    out.truncate(60);
    Ok(out)
}

pub fn save(conn: &Connection, events: &[Event]) -> Result<()> {
    for e in events {
        conn.execute(
            "INSERT INTO events(name, spec, updated) VALUES (?1, ?2, ?3)
             ON CONFLICT(name) DO UPDATE SET spec=?2, updated=?3",
            params![e.name, serde_json::to_string(e)?, util::now_unix()],
        )?;
    }
    Ok(())
}

pub fn saved(conn: &Connection) -> Result<Vec<Event>> {
    let mut q = conn.prepare("SELECT spec FROM events ORDER BY name")?;
    let rows = q.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for r in rows {
        if let Ok(e) = serde_json::from_str(&r?) {
            out.push(e);
        }
    }
    Ok(out)
}

pub fn delete(conn: &Connection, name: &str) -> Result<()> {
    conn.execute("DELETE FROM events WHERE name = ?1", [name])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn sub(name: &str, date: &str) -> SubEvent {
        SubEvent {
            name: name.into(),
            date: date.into(),
            ..Default::default()
        }
    }

    pub fn weddings() -> Vec<Event> {
        vec![
            Event {
                name: "Saira Wedding".into(),
                date_from: "2023-10-12".into(),
                date_to: "2023-10-16".into(),
                sub_events: vec![
                    sub("Mehndi", "2023-10-12"),
                    sub("Baraat", "2023-10-14"),
                    sub("Walima", "2023-10-16"),
                    sub("Teaser", ""),
                ],
                ..Default::default()
            },
            Event {
                name: "Bilal Wedding".into(),
                date_from: "2024-04-07".into(),
                date_to: "2024-04-10".into(),
                sub_events: vec![
                    sub("Mehndi", "2024-04-07"),
                    sub("Baraat", "2024-04-08"),
                    sub("Walima", "2024-04-10"),
                    sub("Photography", ""),
                    sub("Videos", ""),
                ],
                ..Default::default()
            },
        ]
    }

    fn at(y: i32, m: u32, d: u32, h: u32) -> i64 {
        dates::wall(
            NaiveDate::from_ymd_opt(y, m, d)
                .unwrap()
                .and_hms_opt(h, 0, 0)
                .unwrap(),
        )
    }

    fn run(path: &str, folders: &[&str], taken: Option<i64>, source: DateSource) -> Assignment {
        let ev = Evidence {
            path,
            folders: folders.iter().map(|s| s.to_string()).collect(),
            is_video: path.ends_with(".mp4"),
            taken,
            taken_source: source,
        };
        classify(&weddings(), &[ev]).unwrap().remove(0)
    }

    fn expect(a: &Assignment, event: &str, sub: &str, ready: bool) {
        assert_eq!(a.event.as_deref(), Some(event), "{a:?}");
        assert_eq!(a.sub_event, sub, "{a:?}");
        assert_eq!(a.confidence >= crate::plan::READY_CONFIDENCE, ready, "{a:?}");
    }

    #[test]
    fn the_two_weddings_stay_apart() {
        use DateSource::*;
        // Names alone.
        expect(&run(r"D:\x\IMG_1.jpg", &["Saira wedding Mehndi"], Option::None, DateSource::None), "Saira Wedding", "Mehndi", true);
        expect(&run(r"D:\x\a.jpg", &["Bilal wedding photos"], Option::None, DateSource::None), "Bilal Wedding", "Photography", true);
        expect(&run(r"D:\x\SairaWaleema03.jpg", &[], Option::None, DateSource::None), "Saira Wedding", "Walima", true);
        expect(&run(r"D:\x\Saira wedding teaser.mp4", &[], Some(at(2025, 6, 1, 10)), Container), "Saira Wedding", "Teaser", true);
        // Meaningless names, camera dates.
        expect(&run(r"D:\dl\DSC_0042.jpg", &["Downloads"], Some(at(2023, 10, 14, 20)), Camera), "Saira Wedding", "Baraat", true);
        expect(&run(r"D:\dl\VID_88.mp4", &["phone backup"], Some(at(2024, 4, 10, 21)), Container), "Bilal Wedding", "Walima", true);
        // After midnight still belongs to the evening.
        expect(&run(r"D:\dl\DSC_0043.jpg", &[], Some(at(2024, 4, 9, 1)), Camera), "Bilal Wedding", "Baraat", true);
        // A day between functions: event known, part unknown.
        expect(&run(r"D:\dl\DSC_0044.jpg", &[], Some(at(2023, 10, 13, 12)), Camera), "Saira Wedding", MISC, true);
        expect(&run(r"D:\dl\clip.mp4", &[], Some(at(2024, 4, 9, 15)), Camera), "Bilal Wedding", "Videos", true);
    }

    #[test]
    fn uncertainty_goes_to_review() {
        use DateSource::*;
        // Only the file's modified date.
        let a = run(r"D:\dl\a.jpg", &[], Some(at(2023, 10, 14, 12)), Modified);
        assert_eq!(a.event.as_deref(), Some("Saira Wedding"));
        assert!(a.confidence < 0.7, "{a:?}");
        // "wedding" alone identifies neither, and is reported as undecided.
        let mut named = weddings();
        for e in &mut named {
            e.category = "Wedding".into();
        }
        let ev = Evidence {
            path: r"D:\x\wedding.jpg",
            folders: vec!["Wedding".into()],
            is_video: false,
            taken: Option::None,
            taken_source: DateSource::None,
        };
        let a = classify(&named, &[ev]).unwrap().remove(0);
        assert!(a.event.is_none() && a.also_possible.len() == 2, "{a:?}");
        // Both names.
        let a = run(r"D:\x\Bilal at Saira wedding.jpg", &[], Option::None, DateSource::None);
        assert!(a.event.is_none() && a.also_possible.len() == 2, "{a:?}");
        // Name says one, camera date says the other.
        let a = run(r"D:\x\Saira.jpg", &[], Some(at(2024, 4, 8, 12)), Camera);
        assert!(a.confidence < 0.7, "{a:?}");
        // Folder says Mehndi, camera says Baraat day.
        let a = run(r"D:\x\p.jpg", &["Saira Mehndi"], Some(at(2023, 10, 14, 18)), Camera);
        assert!(a.confidence < 0.7, "{a:?}");
        // Screenshot taken during the event.
        let a = run(r"D:\x\Screenshot_1.png", &[], Some(at(2023, 10, 14, 12)), FileName);
        assert!(a.confidence < 0.7, "{a:?}");
        // Unrelated.
        let a = run(r"D:\x\holiday.jpg", &[], Some(at(2023, 5, 5, 12)), Camera);
        assert!(a.event.is_none() && a.also_possible.is_empty());
    }

    #[test]
    fn a_whole_month_does_not_claim_every_picture_taken_in_it() {
        let mut events = weddings();
        events[0].date_from = "2023-10-01".into();
        events[0].date_to = "2023-10-31".into();
        for s in &mut events[0].sub_events {
            s.date.clear();
        }
        let judge = |events: &[Event], path: &str, day: u32| {
            let ev = Evidence {
                path,
                folders: vec!["Camera".into()],
                is_video: false,
                taken: Some(at(2023, 10, day, 12)),
                taken_source: DateSource::Camera,
            };
            classify(events, &[ev]).unwrap().remove(0)
        };
        let everyday = judge(&events, r"D:\dl\DSC_0900.jpg", 25);
        assert_eq!(everyday.event.as_deref(), Some("Saira Wedding"));
        assert!(everyday.confidence < crate::plan::READY_CONFIDENCE, "{everyday:?}");
        // A name is still proof, and so is the day of a named function.
        let named = judge(&events, r"D:\dl\Saira 7.jpg", 25);
        assert!(named.confidence >= crate::plan::READY_CONFIDENCE, "{named:?}");
        events[0].sub_events[1].date = "2023-10-14".into();
        let function = judge(&events, r"D:\dl\DSC_0901.jpg", 14);
        assert_eq!(function.sub_event, "Baraat");
        assert!(function.confidence >= crate::plan::READY_CONFIDENCE, "{function:?}");
    }

    #[test]
    fn plan_over_real_files() {
        let d = crate::util::test_dir();
        let base = d.path().to_string_lossy().into_owned();
        let src = d.path().join("mixed");
        let files = [
            "Downloads/IMG_20231014_200000.jpg",
            "Phone backup/IMG-20240408-WA0001.jpg",
            "Saira wedding Walima/DSC1.jpg",
            "Bilal wedding videos/entry.mp4",
            "Downloads/random.jpg",
            "keep/Saira private.jpg",
        ];
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(86_400);
        for f in files {
            let p = src.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, f).unwrap();
            std::fs::File::options()
                .write(true)
                .open(&p)
                .unwrap()
                .set_modified(old)
                .unwrap();
        }
        let guard = Guard::new(&[], &[base.clone()], None);
        let req = Request {
            events: weddings(),
            sources: vec![src.to_string_lossy().into_owned()],
            destination: format!(r"{base}\Events"),
            untouched: vec![src.join("keep").to_string_lossy().into_owned()],
        };
        let p = build_plan(&req, &guard, &Options::default(), &Cancel::new(), |_| {}).unwrap();
        let dest = |n: &str| {
            p.plan
                .items
                .iter()
                .find(|i| i.source.ends_with(n))
                .map(|i| i.dest.replace(&format!(r"{base}\Events\"), ""))
        };
        assert_eq!(dest("IMG_20231014_200000.jpg").unwrap(), r"Saira Wedding\Baraat\IMG_20231014_200000.jpg");
        assert_eq!(dest("IMG-20240408-WA0001.jpg").unwrap(), r"Bilal Wedding\Baraat\IMG-20240408-WA0001.jpg");
        assert_eq!(dest("DSC1.jpg").unwrap(), r"Saira Wedding\Walima\DSC1.jpg");
        assert_eq!(dest("entry.mp4").unwrap(), r"Bilal Wedding\Videos\entry.mp4");
        assert!(dest("random.jpg").is_none() || !p.plan.items.iter().any(|i| i.source.ends_with("random.jpg") && i.selected));
        assert!(dest("Saira private.jpg").is_none());
        assert!(!d.path().join("Events").exists(), "planning creates nothing");
    }
}
