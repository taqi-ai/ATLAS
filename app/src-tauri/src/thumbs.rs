// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Serves preview pictures to the interface as `thumb://` requests, using a few
//! worker threads so a large grid cannot swamp a small computer.

use atlas_core::media::Com;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use tauri::http::{header, Request, Response, StatusCode};
use tauri::UriSchemeResponder;

struct Job {
    cache: PathBuf,
    path: String,
    size: u32,
    responder: UriSchemeResponder,
}

pub struct Pool {
    queue: Mutex<Sender<Job>>,
}

fn decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn empty(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .body(Vec::new())
        .expect("valid response")
}

fn work(queue: Arc<Mutex<Receiver<Job>>>) {
    let _com = Com::init();
    loop {
        let job = {
            let rx = queue.lock().unwrap_or_else(|e| e.into_inner());
            rx.recv()
        };
        let Ok(job) = job else { return };
        // A damaged file must not take a worker down.
        let made = std::panic::catch_unwind(|| {
            atlas_core::thumbs::cached(&job.cache, &job.path, job.size)
                .and_then(|f| Ok(std::fs::read(f)?))
        });
        job.responder.respond(match made {
            Ok(Ok(bytes)) => Response::builder()
                .header(header::CONTENT_TYPE, "image/jpeg")
                .header(header::CACHE_CONTROL, "max-age=600")
                .body(bytes)
                .expect("valid response"),
            _ => empty(StatusCode::NOT_FOUND),
        });
    }
}

impl Pool {
    pub fn start() -> Pool {
        let (tx, rx) = channel();
        let rx = Arc::new(Mutex::new(rx));
        let n = std::thread::available_parallelism()
            .map(|n| (n.get() / 2).clamp(1, 4))
            .unwrap_or(2);
        for _ in 0..n {
            let rx = rx.clone();
            std::thread::spawn(move || work(rx));
        }
        Pool {
            queue: Mutex::new(tx),
        }
    }

    /// URL form: `http://thumb.localhost/<encoded path>?s=256`.
    pub fn serve(&self, cache: PathBuf, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
        let uri = request.uri();
        let path = decode(uri.path().trim_start_matches('/'));
        let size = uri
            .query()
            .and_then(|q| q.strip_prefix("s="))
            .and_then(|s| s.parse().ok())
            .unwrap_or(256);
        let Some(path) = path.filter(|p| std::path::Path::new(p).is_absolute()) else {
            responder.respond(empty(StatusCode::BAD_REQUEST));
            return;
        };
        let tx = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        let _ = tx.send(Job {
            cache,
            path,
            size,
            responder,
        });
    }
}
