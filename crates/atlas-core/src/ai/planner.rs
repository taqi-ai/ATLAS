// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Turns a person's description into event definitions, then checks every name
//! and date against what the person actually wrote. A model cannot add an event
//! the user did not mention.

use super::runtime::Server;
use crate::events::{self, Event, SubEvent};
use anyhow::{bail, Context, Result};
use chrono::{Datelike, NaiveDate};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;

const SYSTEM: &str = "You convert a description of someone's photo and video events into JSON. \
Use only names, parts and dates that appear in the description. Never invent a name or a date. \
Keep separate occasions as separate events. Dates are YYYY-MM-DD. If only a month is given, \
dateFrom is its first day and dateTo its last day. Leave a date empty if it is not stated. \
subEvents are the functions or folders the person lists for that event.";

fn schema() -> Value {
    let text = json!({"type": "string", "maxLength": 80});
    let list = json!({"type": "array", "items": text, "maxItems": 12});
    json!({
        "type": "object",
        "properties": {
            "events": {
                "type": "array",
                "maxItems": 12,
                "items": {
                    "type": "object",
                    "properties": {
                        "name": text,
                        "category": text,
                        "dateFrom": text,
                        "dateTo": text,
                        "keywords": list,
                        "subEvents": {
                            "type": "array",
                            "maxItems": 16,
                            "items": {
                                "type": "object",
                                "properties": {"name": text, "date": text},
                                "required": ["name", "date"]
                            }
                        }
                    },
                    "required": ["name", "category", "dateFrom", "dateTo", "keywords", "subEvents"]
                }
            }
        },
        "required": ["events"]
    })
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub events: Vec<Event>,
    /// What was removed or changed, and why. Shown to the user.
    pub warnings: Vec<String>,
}

const MONTHS: [&str; 12] = [
    "january", "february", "march", "april", "may", "june", "july", "august", "september",
    "october", "november", "december",
];

struct Source {
    words: HashSet<String>,
    numbers: HashSet<u32>,
}

impl Source {
    fn new(text: &str) -> Source {
        Source {
            words: events::tokens(text).into_iter().collect(),
            numbers: text
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|n| n.parse().ok())
                .collect(),
        }
    }

    /// Every word of a name must come from the description. "Saira's" is
    /// split into "saira" and "s", so possessives match.
    fn mentions(&self, name: &str) -> bool {
        let t = events::tokens(name);
        !t.is_empty()
            && t.iter().all(|w| {
                self.words.contains(w)
                    || w.strip_suffix('s').is_some_and(|s| self.words.contains(s))
                    || self.words.contains(&format!("{w}s"))
            })
    }

    fn has_month(&self, m: u32) -> bool {
        let full = MONTHS[m as usize - 1];
        self.words.contains(full) || self.words.contains(&full[..3]) || self.numbers.contains(&m)
    }

    /// The year and month must be mentioned, and for a day inside a month, the
    /// day too. The first and last days stand for a whole month.
    fn supports(&self, d: NaiveDate, may_bound_month: bool) -> bool {
        let year = d.year() as u32;
        if !(self.numbers.contains(&year) || self.numbers.contains(&(year % 100)))
            || !self.has_month(d.month())
        {
            return false;
        }
        let bounds = d.day() == 1
            || d.succ_opt().is_some_and(|n| n.month() != d.month());
        self.numbers.contains(&d.day()) || (may_bound_month && bounds)
    }
}

fn checked_date(
    source: &Source,
    raw: &str,
    bound: bool,
    what: &str,
    warnings: &mut Vec<String>,
) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return String::new();
    }
    match events::parse_date(raw) {
        Ok(Some(d)) if source.supports(d, bound) => raw.to_string(),
        _ => {
            warnings.push(format!(
                "Removed the date {raw} for {what}: your description does not state it. Add it yourself if it is right."
            ));
            String::new()
        }
    }
}

/// Validate a model's answer against the description it was given.
pub fn validate(description: &str, answer: &str) -> Result<Proposal> {
    let v: Value = serde_json::from_str(answer.trim()).context("The model's answer was not valid")?;
    let source = Source::new(description);
    let mut out = Proposal::default();
    let text = |v: &Value| v.as_str().unwrap_or("").trim().chars().take(80).collect::<String>();
    let mut seen = HashSet::new();
    // Small models date every part. One summary reads better than many lines.
    let mut dropped_part_dates = Vec::new();
    for e in v["events"].as_array().into_iter().flatten().take(12) {
        let name = text(&e["name"]);
        if !source.mentions(&name) {
            if !name.is_empty() {
                out.warnings.push(format!(
                    "Ignored an event called \"{name}\" because you did not mention that name."
                ));
            }
            continue;
        }
        if !seen.insert(events::tokens(&name)) {
            continue;
        }
        let from = checked_date(&source, &text(&e["dateFrom"]), true, &name, &mut out.warnings);
        let mut to = checked_date(&source, &text(&e["dateTo"]), true, &name, &mut out.warnings);
        if !from.is_empty() && !to.is_empty() && to < from {
            to = String::new();
        }
        let mut subs = Vec::new();
        let mut sub_seen = HashSet::new();
        for s in e["subEvents"].as_array().into_iter().flatten().take(16) {
            let sub = text(&s["name"]);
            if !source.mentions(&sub) {
                if !sub.is_empty() {
                    out.warnings.push(format!(
                        "Ignored the part \"{sub}\" of {name}: you did not mention it."
                    ));
                }
                continue;
            }
            if !sub_seen.insert(events::tokens(&sub)) {
                continue;
            }
            let date = checked_date(
                &source,
                &text(&s["date"]),
                false,
                &sub,
                &mut dropped_part_dates,
            );
            subs.push(SubEvent {
                name: sub,
                date,
                keywords: vec![],
            });
        }
        out.events.push(Event {
            category: text(&e["category"]),
            date_from: from,
            date_to: to,
            keywords: e["keywords"]
                .as_array()
                .into_iter()
                .flatten()
                .map(text)
                .filter(|k| source.mentions(k))
                .take(12)
                .collect(),
            sub_events: subs,
            known_folders: vec![],
            name,
        });
    }
    if out.events.is_empty() {
        bail!("The model did not find any event you described. Add the events by hand, or describe them with their names.");
    }
    if !dropped_part_dates.is_empty() {
        out.warnings.push(
            "Left dates of some parts empty: your description does not state them. Add the days you know, which sorts photos better."
                .into(),
        );
    }
    super::grounding::apply(description, &mut out);
    Ok(out)
}

pub fn plan_events(server: &mut Server, description: &str) -> Result<Proposal> {
    let description = description.trim();
    if description.is_empty() {
        bail!("Describe your events first");
    }
    if description.chars().count() > 4000 {
        bail!("Please keep the description under 4000 characters");
    }
    let reply = server.chat(SYSTEM, json!(description), Some(&schema()), 1200)?;
    if reply.truncated {
        bail!("The answer was cut off. Describe fewer events at a time");
    }
    validate(description, &reply.text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "I am organising two weddings. Saira's wedding happened in October 2023 \
and Bilal's was in April 2024. Saira's wedding has separate Mehndi, Baraat and Walima \
functions. Keep them separate. Make a teaser folder for Saira's wedding videos.";

    #[test]
    fn keeps_what_was_said_and_drops_what_was_invented() {
        let answer = r#"{"events":[
          {"name":"Saira Wedding","category":"Wedding","dateFrom":"2023-10-01","dateTo":"2023-10-31",
           "keywords":["Saira","Fatima"],
           "subEvents":[{"name":"Mehndi","date":"2023-10-12"},{"name":"Baraat","date":""},
                        {"name":"Walima","date":""},{"name":"Teaser","date":""},{"name":"Sangeet","date":""}]},
          {"name":"Bilal Wedding","category":"Wedding","dateFrom":"2024-04-01","dateTo":"2024-04-30",
           "keywords":[],"subEvents":[]},
          {"name":"Zara Birthday","category":"Birthday","dateFrom":"","dateTo":"","keywords":[],"subEvents":[]}
        ]}"#;
        let p = validate(TEXT, answer).unwrap();
        assert_eq!(p.events.len(), 2);
        let r = &p.events[0];
        assert_eq!((r.date_from.as_str(), r.date_to.as_str()), ("2023-10-01", "2023-10-31"));
        let subs: Vec<_> = r.sub_events.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(subs, ["Mehndi", "Baraat", "Walima", "Teaser"]);
        assert_eq!(r.sub_events[0].date, "", "the 12th was never stated");
        assert_eq!(r.keywords, ["Saira"]);
        assert!(p.warnings.iter().any(|w| w.contains("Zara")));
        assert!(p.warnings.iter().any(|w| w.contains("Sangeet")));
        assert!(validate(TEXT, "not json").is_err());
    }
}
