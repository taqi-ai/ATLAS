// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Corrects a model's reading using the person's own sentences. A small model
//! often gives one event the parts or dates of another, so which month and which
//! parts belong to which event is read from the text itself where it is plain.

use super::planner::Proposal;
use crate::events::{self, Event, SubEvent, OCCASIONS, SYNONYMS};
use chrono::{Datelike, NaiveDate};
use std::collections::{BTreeSet, HashSet};

/// Words that, written in a sentence about one event, name a part of it. Words
/// with everyday meanings, such as "ring", are left to the model.
const PARTS: &[&str] = &[
    "mehndi", "mehendi", "mehandi", "baraat", "barat", "walima", "valima", "nikah", "nikkah",
    "haldi", "mayun", "sangeet", "dholki", "rukhsati", "engagement", "mangni", "teaser",
    "trailer", "highlights",
];

const MONTHS: [&str; 12] = [
    "january", "february", "march", "april", "may", "june", "july", "august", "september",
    "october", "november", "december",
];

fn sentences(text: &str) -> Vec<&str> {
    text.split(['.', '!', '?', '\n', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect()
}

/// Smaller pieces, so that "A was in May 2024 and B in June 2025" keeps each
/// month with its own event.
fn clauses(text: &str) -> Vec<String> {
    sentences(text)
        .into_iter()
        .flat_map(|s| {
            let mut s = format!(" {} ", s.to_lowercase());
            for joint in [" and ", " but ", " while ", " whereas "] {
                s = s.replace(joint, "\n");
            }
            s.split('\n').map(String::from).collect::<Vec<_>>()
        })
        .collect()
}

fn words(text: &str) -> HashSet<String> {
    events::tokens(text).into_iter().collect()
}

/// The words that tell this event apart from others.
fn identity(name: &str) -> Vec<String> {
    let all = events::tokens(name);
    let distinct: Vec<String> = all
        .iter()
        .filter(|t| events::is_distinctive(t))
        .cloned()
        .collect();
    if distinct.is_empty() {
        all
    } else {
        distinct
    }
}

/// Which events a piece of text speaks about.
fn mentioned(text: &str, names: &[Vec<String>]) -> BTreeSet<usize> {
    let w = words(text);
    names
        .iter()
        .enumerate()
        .filter(|(_, n)| !n.is_empty() && n.iter().all(|t| w.contains(t)))
        .map(|(i, _)| i)
        .collect()
}

/// Every spelling that means the same part.
fn spellings(part: &str) -> Vec<Vec<String>> {
    let own = events::tokens(part);
    let mut out = vec![own.clone()];
    for group in SYNONYMS {
        if own.iter().any(|w| group.contains(&w.as_str())) {
            out.extend(group.iter().map(|g| vec![g.to_string()]));
        }
    }
    out
}

fn names_part(sentence: &str, part: &str) -> bool {
    let w = words(sentence);
    spellings(part)
        .iter()
        .any(|s| !s.is_empty() && s.iter().all(|t| w.contains(t)))
}

fn capitalised(word: &str) -> String {
    let mut c = word.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

fn month_bounds(year: i32, month: u32) -> Option<(NaiveDate, NaiveDate)> {
    let first = NaiveDate::from_ymd_opt(year, month, 1)?;
    let last = first.checked_add_months(chrono::Months::new(1))?.pred_opt()?;
    Some((first, last))
}

/// A month and year written without a day, in a clause about exactly one event.
fn stated_months(description: &str, names: &[Vec<String>]) -> Vec<BTreeSet<(i32, u32)>> {
    let mut out = vec![BTreeSet::new(); names.len()];
    for clause in clauses(description) {
        let who = mentioned(&clause, names);
        if who.len() != 1 {
            continue;
        }
        let w = events::tokens(&clause);
        let months: Vec<u32> = w
            .iter()
            .filter_map(|t| {
                MONTHS
                    .iter()
                    .position(|m| t == m || (t.len() == 3 && m.starts_with(t.as_str())))
                    .map(|i| i as u32 + 1)
            })
            .collect();
        let numbers: Vec<i32> = clause
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|n| n.parse().ok())
            .collect();
        let years: Vec<i32> = numbers
            .iter()
            .copied()
            .filter(|n| (1990..=2100).contains(n))
            .collect();
        // Any other number may be a day, which the month alone would lose.
        if months.len() == 1 && years.len() == 1 && numbers.len() == 1 {
            out[*who.first().expect("one")].insert((years[0], months[0]));
        }
    }
    out
}

fn fix_dates(event: &mut Event, stated: &BTreeSet<(i32, u32)>, warnings: &mut Vec<String>) {
    if stated.len() != 1 {
        return;
    }
    let &(year, month) = stated.first().expect("one");
    let Some((first, last)) = month_bounds(year, month) else {
        return;
    };
    let (from, to) = (first.to_string(), last.to_string());
    if event.date_from != from || event.date_to != to {
        warnings.push(format!(
            "Set {} to {} {year}, the whole month, from your description.",
            event.name,
            capitalised(MONTHS[first.month0() as usize]),
        ));
        event.date_from = from;
        event.date_to = to;
    }
}

pub fn apply(description: &str, proposal: &mut Proposal) {
    // "Sara's Wedding" makes a clumsy folder name.
    for e in &mut proposal.events {
        e.name = e.name.replace("'s ", " ").replace("\u{2019}s ", " ");
    }
    let names: Vec<Vec<String>> = proposal.events.iter().map(|e| identity(&e.name)).collect();
    let labels: Vec<String> = proposal.events.iter().map(|e| e.name.clone()).collect();
    let stated = stated_months(description, &names);
    let sentences = sentences(description);
    let warnings = &mut proposal.warnings;
    for (i, event) in proposal.events.iter_mut().enumerate() {
        fix_dates(event, &stated[i], warnings);

        // A part written only alongside other events does not belong here.
        event.sub_events.retain(|part| {
            let mut others = BTreeSet::new();
            for s in sentences.iter().filter(|s| names_part(s, &part.name)) {
                let who = mentioned(s, &names);
                if who.is_empty() || who.contains(&i) {
                    return true;
                }
                others.extend(who);
            }
            if others.is_empty() {
                return true;
            }
            let list: Vec<&str> = others.iter().map(|&o| labels[o].as_str()).collect();
            warnings.push(format!(
                "Left \"{}\" off {}: you mention it only with {}. Add it if it belongs to both.",
                part.name,
                labels[i],
                list.join(" and ")
            ));
            false
        });

        // A part the model missed, named in a sentence about this event alone.
        for s in &sentences {
            let who = mentioned(s, &names);
            let w = words(s);
            let negated = ["no", "not", "without", "except"].iter().any(|n| w.contains(*n));
            if who.len() != 1 || !who.contains(&i) || negated {
                continue;
            }
            for word in events::tokens(s) {
                if PARTS.contains(&word.as_str())
                    && !event
                        .sub_events
                        .iter()
                        .any(|p| spellings(&p.name).contains(&vec![word.clone()]))
                {
                    let name = capitalised(&word);
                    warnings.push(format!(
                        "Added \"{name}\" to {} because your description mentions it.",
                        labels[i]
                    ));
                    event.sub_events.push(SubEvent {
                        name,
                        date: String::new(),
                        keywords: vec![],
                    });
                }
            }
        }

        // The category is the kind of occasion, and other names must be names.
        event.category = events::tokens(&event.name)
            .into_iter()
            .find(|t| OCCASIONS.contains(&t.as_str()))
            .map(|t| capitalised(&t))
            .unwrap_or_default();
        let parts: Vec<String> = event.sub_events.iter().map(|p| p.name.clone()).collect();
        event.keywords.retain(|k| {
            events::tokens(k).iter().any(|t| events::is_distinctive(t))
                && !parts.iter().any(|p| names_part(k, p))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::super::planner::validate;

    const TEXT: &str = "I am organising two weddings. Saira's wedding happened in October 2023 \
and Bilal's was in April 2024. Saira's wedding has separate Mehndi, Baraat and Walima \
functions. Some photos are already in folders, while the rest are mixed in Downloads and my \
phone backup. Keep these two weddings separate. Make a teaser folder for Saira's wedding videos.";

    /// The shape of a real Qwen2.5 0.5B answer to a description like `TEXT`,
    /// with the names and dates changed.
    const SMALL_MODEL: &str = r#"{"events":[
      {"name":"Saira's Wedding","category":"Saira's Wedding","dateFrom":"2023-10-31","dateTo":"2023-10-31",
       "keywords":["Mehndi","Baraat","Walima"],
       "subEvents":[{"name":"Mehndi","date":"2023-10-31"},{"name":"Baraat","date":"2023-10-31"},{"name":"Walima","date":"2023-10-31"}]},
      {"name":"Bilal's Wedding","category":"Bilal's Wedding","dateFrom":"2024-04-30","dateTo":"2024-04-30",
       "keywords":["Mehndi","Baraat","Walima"],
       "subEvents":[{"name":"Mehndi","date":"2024-04-30"},{"name":"Baraat","date":"2024-04-30"},{"name":"Walima","date":"2024-04-30"}]}
    ]}"#;

    #[test]
    fn a_small_models_mistakes_are_corrected_from_the_text() {
        let p = validate(TEXT, SMALL_MODEL).unwrap();
        let [r, a] = &p.events[..] else {
            panic!("two events: {:?}", p.events)
        };
        let parts = |e: &crate::events::Event| {
            e.sub_events
                .iter()
                .map(|s| s.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!((r.name.as_str(), a.name.as_str()), ("Saira Wedding", "Bilal Wedding"));
        assert_eq!((r.date_from.as_str(), r.date_to.as_str()), ("2023-10-01", "2023-10-31"));
        assert_eq!((a.date_from.as_str(), a.date_to.as_str()), ("2024-04-01", "2024-04-30"));
        assert_eq!(parts(r), ["Mehndi", "Baraat", "Walima", "Teaser"]);
        assert!(parts(a).is_empty(), "{:?}", parts(a));
        assert_eq!(r.category, "Wedding");
        assert!(r.keywords.is_empty() && a.keywords.is_empty());
        assert!(r.sub_events.iter().all(|s| s.date.is_empty()));
    }

    #[test]
    fn shared_and_unattributed_parts_are_kept() {
        let text = "Sara Wedding and Ali Wedding. Both had a Mehndi. Ali had a Walima.";
        let answer = r#"{"events":[
          {"name":"Sara Wedding","category":"","dateFrom":"","dateTo":"","keywords":[],
           "subEvents":[{"name":"Mehndi","date":""},{"name":"Walima","date":""}]},
          {"name":"Ali Wedding","category":"","dateFrom":"","dateTo":"","keywords":[],
           "subEvents":[{"name":"Mehndi","date":""}]}]}"#;
        let p = validate(text, answer).unwrap();
        let names = |i: usize| {
            p.events[i]
                .sub_events
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(0), ["Mehndi"]);
        assert_eq!(names(1), ["Mehndi", "Walima"]);
    }

    #[test]
    fn a_day_the_person_wrote_is_not_widened_to_the_month() {
        let text = "Sara Wedding was on 14 October 2023.";
        let answer = r#"{"events":[{"name":"Sara Wedding","category":"","dateFrom":"2023-10-14",
          "dateTo":"2023-10-14","keywords":[],"subEvents":[]}]}"#;
        let p = validate(text, answer).unwrap();
        assert_eq!(p.events[0].date_from, "2023-10-14");
        assert_eq!(p.events[0].date_to, "2023-10-14");
    }
}
