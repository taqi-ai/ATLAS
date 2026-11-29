// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Resumable, verified downloads of catalogue files. The only network code in
//! the engine, and it runs only when the user asks.

use super::catalog::File;
use crate::util::Cancel;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub file: String,
    pub received: u64,
    pub total: u64,
    pub bytes_per_second: u64,
    /// downloading | verifying
    pub stage: String,
}

pub fn part_file(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.part"))
}

pub fn sha256_file(path: &Path, cancel: &Cancel) -> Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        cancel.check()?;
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Copy `source` into the part file, which already holds `have` bytes.
fn append(
    part: &Path,
    mut source: impl Read,
    have: u64,
    file: &File,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(&Progress),
) -> Result<()> {
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(have > 0)
        .write(true)
        .truncate(have == 0)
        .open(part)?;
    let started = Instant::now();
    let mut last = Instant::now();
    let mut received = have;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        cancel.check()?;
        let n = source.read(&mut buf).context("The connection was interrupted")?;
        if n == 0 {
            break;
        }
        received += n as u64;
        if received > file.size {
            bail!("The server sent more data than expected");
        }
        out.write_all(&buf[..n])?;
        if last.elapsed().as_millis() > 200 {
            last = Instant::now();
            on_progress(&Progress {
                file: file.name.into(),
                received,
                total: file.size,
                bytes_per_second: ((received - have) as f64
                    / started.elapsed().as_secs_f64().max(0.001))
                    as u64,
                stage: "downloading".into(),
            });
        }
    }
    out.sync_all()?;
    Ok(())
}

/// Check size and checksum, then give the file its real name.
fn finish(
    dir: &Path,
    file: &File,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(&Progress),
) -> Result<PathBuf> {
    let part = part_file(dir, file.name);
    let size = std::fs::metadata(&part)?.len();
    if size < file.size {
        bail!("The download stopped early. Start it again to continue");
    }
    on_progress(&Progress {
        file: file.name.into(),
        received: size,
        total: file.size,
        bytes_per_second: 0,
        stage: "verifying".into(),
    });
    if sha256_file(&part, cancel)? != file.sha256 {
        std::fs::remove_file(&part)?;
        bail!("The downloaded file failed its checksum and was discarded");
    }
    let done = dir.join(file.name);
    std::fs::rename(&part, &done)?;
    Ok(done)
}

/// Download a catalogue file into `dir`. Cancelling keeps what has arrived, and
/// calling again continues from there.
pub fn fetch(
    dir: &Path,
    file: &File,
    cancel: &Cancel,
    mut on_progress: impl FnMut(&Progress),
) -> Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let done = dir.join(file.name);
    if std::fs::metadata(&done).is_ok_and(|m| m.len() == file.size) {
        return Ok(done);
    }
    let part = part_file(dir, file.name);
    let mut have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if have > file.size {
        std::fs::remove_file(&part)?;
        have = 0;
    }
    if have < file.size {
        if let Some((_, free)) = crate::winfs::disk_space(dir) {
            if free < file.size - have + (256 << 20) {
                bail!("Not enough free space for this download");
            }
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(std::time::Duration::from_secs(30)))
            .timeout_recv_response(Some(std::time::Duration::from_secs(60)))
            .user_agent("ATLAS")
            .https_only(true)
            .build()
            .into();
        let mut request = agent.get(file.url);
        if have > 0 {
            request = request.header("Range", format!("bytes={have}-"));
        }
        let response = request.call().context("Could not reach the download server")?;
        // A server that ignores the range sends the whole file again.
        if response.status().as_u16() != 206 {
            have = 0;
        }
        append(
            &part,
            response.into_body().into_reader(),
            have,
            file,
            cancel,
            &mut on_progress,
        )?;
    }
    finish(dir, file, cancel, &mut on_progress)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ABC: File = File {
        name: "abc.bin",
        url: "https://example.invalid/abc.bin",
        size: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };

    #[test]
    fn resumes_and_verifies_without_a_network() {
        let d = crate::util::test_dir();
        let part = part_file(d.path(), ABC.name);
        let c = Cancel::new();
        append(&part, &b"a"[..], 0, &ABC, &c, &mut |_| {}).unwrap();
        assert!(finish(d.path(), &ABC, &c, &mut |_| {}).is_err());
        append(&part, &b"bc"[..], 1, &ABC, &c, &mut |_| {}).unwrap();
        let done = finish(d.path(), &ABC, &c, &mut |_| {}).unwrap();
        assert_eq!(std::fs::read(done).unwrap(), b"abc");
    }

    #[test]
    fn a_wrong_file_is_discarded() {
        let d = crate::util::test_dir();
        let part = part_file(d.path(), ABC.name);
        std::fs::write(&part, b"xyz").unwrap();
        assert!(finish(d.path(), &ABC, &Cancel::new(), &mut |_| {}).is_err());
        assert!(!part.exists());
        assert!(append(&part, &b"too long"[..], 0, &ABC, &Cancel::new(), &mut |_| {}).is_err());
    }
}
