// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Pictures that look alike. Looking alike is never treated as being identical,
//! and nothing here removes anything.

use crate::media::{Com, IndexProgress};
use crate::thumbs;
use crate::util::{extension_of, Cancel};
use anyhow::Result;
use image::imageops::FilterType;
use image::DynamicImage;
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::HashMap;

/// Difference hash: whether brightness rises between neighbours in a 9x8 copy.
pub fn dhash(img: &DynamicImage) -> u64 {
    let small = img.resize_exact(9, 8, FilterType::Triangle).to_luma8();
    let mut h = 0u64;
    for y in 0..8 {
        for x in 0..8 {
            h = (h << 1) | u64::from(small.get_pixel(x, y)[0] < small.get_pixel(x + 1, y)[0]);
        }
    }
    h
}

/// Compute hashes for library photos that do not have one yet.
pub fn hash_library(
    conn: &mut Connection,
    cache: &std::path::Path,
    cancel: &Cancel,
    mut on_progress: impl FnMut(&IndexProgress),
) -> Result<u64> {
    let todo: Vec<(String, String)> = conn
        .prepare("SELECT key, path FROM media WHERE kind='photo' AND phash IS NULL")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let _com = Com::init();
    let total = todo.len() as u64;
    let mut done = 0;
    let mut hashed = 0;
    for chunk in todo.chunks(32) {
        cancel.check()?;
        let results: Vec<(String, u64)> = chunk
            .iter()
            .filter_map(|(key, path)| {
                let file = thumbs::cached(cache, path, 96).ok()?;
                Some((key.clone(), dhash(&image::open(file).ok()?)))
            })
            .collect();
        let tx = conn.transaction()?;
        for (key, h) in &results {
            tx.execute(
                "UPDATE media SET phash=?2 WHERE key=?1",
                params![key, *h as i64],
            )?;
        }
        tx.commit()?;
        hashed += results.len() as u64;
        done += chunk.len() as u64;
        on_progress(&IndexProgress {
            done,
            total,
            current: chunk[0].1.clone(),
        });
    }
    Ok(hashed)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub path: String,
    pub size: u64,
    pub width: u32,
    pub height: u32,
    pub taken: Option<i64>,
    pub camera: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    /// burst | resized | format | lookalike
    pub relation: String,
    pub explanation: String,
    pub versions: Vec<Version>,
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Indices of hashes within `distance` bits of one another.
pub fn cluster(hashes: &[u64], distance: u32) -> Vec<Vec<usize>> {
    // If two hashes differ in at most `distance` bits, at least one of
    // `distance + 1` bit bands is identical, so only band matches are compared.
    let bands = (distance + 1).min(16);
    let mut parent: Vec<usize> = (0..hashes.len()).collect();
    for band in 0..bands {
        let start = band * 64 / bands;
        let end = (band + 1) * 64 / bands;
        let mask = (u64::MAX >> (64 - (end - start))) << start;
        let mut buckets: HashMap<u64, Vec<usize>> = HashMap::new();
        for (i, h) in hashes.iter().enumerate() {
            let bucket = buckets.entry(h & mask).or_default();
            // Flat pictures share a bucket; cap the work they can cause.
            for &j in bucket.iter().rev().take(400) {
                if (hashes[j] ^ h).count_ones() <= distance {
                    let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                    if a != b {
                        parent[a] = b;
                    }
                }
            }
            bucket.push(i);
        }
    }
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for i in 0..hashes.len() {
        groups.entry(find(&mut parent, i)).or_default().push(i);
    }
    let mut out: Vec<Vec<usize>> = groups.into_values().filter(|g| g.len() > 1).collect();
    out.sort_by_key(|g| g[0]);
    out
}

fn describe(v: &[Version]) -> (&'static str, &'static str) {
    let times: Vec<i64> = v.iter().filter_map(|x| x.taken).collect();
    let span = times.iter().max().unwrap_or(&0) - times.iter().min().unwrap_or(&0);
    let same_dims = v.iter().all(|x| x.width == v[0].width && x.height == v[0].height);
    let same_ext = v.iter().all(|x| extension_of(&x.path) == extension_of(&v[0].path));
    let ratio = |x: &Version| x.width as f64 / x.height.max(1) as f64;
    let same_shape = v.iter().all(|x| (ratio(x) - ratio(&v[0])).abs() < 0.02);
    if times.len() == v.len() && span <= 10 && same_dims && !v[0].camera.is_empty() {
        ("burst", "Taken seconds apart on one camera. Each shot is different.")
    } else if !same_dims && same_shape && v[0].width > 0 {
        ("resized", "The same view at different sizes. One may be a smaller copy.")
    } else if !same_ext {
        ("format", "Similar pictures saved in different formats.")
    } else {
        ("lookalike", "These look alike. They may be edits or separate shots, so compare them.")
    }
}

pub fn groups(conn: &Connection, distance: u32, limit: usize) -> Result<Vec<Group>> {
    let rows: Vec<(u64, Version)> = conn
        .prepare(
            "SELECT phash, path, size, width, height, taken, camera FROM media
             WHERE kind='photo' AND phash IS NOT NULL ORDER BY taken, key",
        )?
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)? as u64,
                Version {
                    path: r.get(1)?,
                    size: r.get::<_, i64>(2)? as u64,
                    width: r.get(3)?,
                    height: r.get(4)?,
                    taken: r.get(5)?,
                    camera: r.get(6)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    // A blank or single-colour picture hashes to zero and matches every other.
    let rows: Vec<_> = rows.into_iter().filter(|(h, _)| *h != 0 && *h != u64::MAX).collect();
    let hashes: Vec<u64> = rows.iter().map(|r| r.0).collect();
    let mut out: Vec<Group> = cluster(&hashes, distance.min(12))
        .into_iter()
        .map(|g| {
            let versions: Vec<Version> = g.iter().take(60).map(|&i| rows[i].1.clone()).collect();
            let (relation, explanation) = describe(&versions);
            Group {
                relation: relation.into(),
                explanation: explanation.into(),
                versions,
            }
        })
        .collect();
    out.sort_by_key(|g| std::cmp::Reverse(g.versions.iter().map(|v| v.size).sum::<u64>()));
    out.truncate(limit);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn a_resized_copy_matches_and_a_different_picture_does_not() {
        let make = |f: &dyn Fn(u32, u32) -> u8| {
            DynamicImage::ImageRgb8(RgbImage::from_fn(240, 160, |x, y| Rgb([f(x, y); 3])))
        };
        let a = make(&|x, y| ((x / 30 + y / 20) % 2 * 200 + x / 6) as u8);
        let small = a.resize_exact(120, 80, FilterType::Lanczos3);
        let other = make(&|x, y| (255 - (x * y / 160).min(255)) as u8);
        let h = [dhash(&a), dhash(&small), dhash(&other)];
        let g = cluster(&h, 6);
        assert_eq!(g, vec![vec![0, 1]], "{h:x?}");
    }

    #[test]
    fn banding_finds_every_close_pair() {
        let base = 0x0123_4567_89ab_cdefu64;
        let spread = base ^ (1 << 1) ^ (1 << 12) ^ (1 << 23) ^ (1 << 34) ^ (1 << 45) ^ (1 << 56);
        assert_eq!(cluster(&[base, spread], 6).len(), 1);
        assert!(cluster(&[base, !base], 6).is_empty());
    }
}
