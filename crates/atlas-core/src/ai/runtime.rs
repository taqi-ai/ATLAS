// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Runs llama.cpp's server as a child process on this computer only, and talks
//! to it over the loopback address with a one-time key.

use super::catalog;
use crate::util::Cancel;
use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::net::TcpListener;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const EXE: &str = "llama-server.exe";

/// The server program inside the runtime folder, if installed.
pub fn find_server(runtime_dir: &Path) -> Option<PathBuf> {
    let base = runtime_dir.join(catalog::RUNTIME_VERSION);
    let mut stack = vec![base];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).ok()?.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push(e.path());
            } else if e.file_name().eq_ignore_ascii_case(EXE) {
                return Some(e.path());
            }
        }
    }
    None
}

/// Unpack the verified runtime archive.
pub fn install(archive: &Path, runtime_dir: &Path, cancel: &Cancel) -> Result<PathBuf> {
    let target = runtime_dir.join(catalog::RUNTIME_VERSION);
    let staging = runtime_dir.join(format!("{}.installing", catalog::RUNTIME_VERSION));
    if staging.exists() {
        std::fs::remove_dir_all(&staging)?;
    }
    let mut zip = zip::ZipArchive::new(std::fs::File::open(archive)?)?;
    for i in 0..zip.len() {
        cancel.check()?;
        let mut entry = zip.by_index(i)?;
        // `enclosed_name` rejects absolute paths and `..`.
        let name = entry
            .enclosed_name()
            .ok_or_else(|| anyhow!("The archive holds an unsafe path"))?;
        let out = staging.join(name);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else {
            std::fs::create_dir_all(out.parent().expect("has parent"))?;
            std::io::copy(&mut entry, &mut std::fs::File::create(&out)?)?;
        }
    }
    if target.exists() {
        std::fs::remove_dir_all(&target)?;
    }
    std::fs::rename(&staging, &target)?;
    find_server(runtime_dir).ok_or_else(|| anyhow!("The archive did not contain {EXE}"))
}

/// A Windows job that ends the model process if this app ends for any reason.
struct Job(windows::Win32::Foundation::HANDLE);
// SAFETY: a job handle may be closed from any thread.
unsafe impl Send for Job {}
impl Job {
    fn holding(child: &Child) -> Option<Job> {
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::JobObjects::*;
        // SAFETY: the child handle is valid while `child` lives; the job handle
        // is owned by the returned value.
        unsafe {
            let job = CreateJobObjectW(None, None).ok()?;
            let job = Job(job);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&info) as u32,
            )
            .ok()?;
            AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())).ok()?;
            Some(job)
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: closed exactly once.
        unsafe {
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
        }
    }
}

pub struct Server {
    child: Child,
    _job: Option<Job>,
    base: String,
    key: String,
    pub model: String,
    pub vision: bool,
    pub last_used: Instant,
}

pub struct Launch<'a> {
    pub exe: &'a Path,
    pub model_id: &'a str,
    pub model: &'a Path,
    pub projector: Option<&'a Path>,
    pub threads: usize,
    pub context: u32,
    pub log: &'a Path,
}

fn random_key() -> String {
    use std::hash::{BuildHasher, Hasher};
    // RandomState is seeded from the operating system's random source.
    let mut s = String::new();
    for i in 0..4u64 {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(i);
        s.push_str(&format!("{:016x}", h.finish()));
    }
    s
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        // Never send loopback traffic through a proxy.
        .proxy(None)
        .build()
        .into()
}

impl Server {
    pub fn start(l: Launch, cancel: &Cancel) -> Result<Server> {
        if !l.model.is_file() {
            bail!("The model file is missing");
        }
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let key = random_key();
        let threads = if l.threads == 0 {
            std::thread::available_parallelism()
                .map(|n| (n.get() / 2).clamp(1, 8))
                .unwrap_or(2)
        } else {
            l.threads
        };
        let log = std::fs::File::create(l.log)?;
        let mut cmd = Command::new(l.exe);
        cmd.arg("-m")
            .arg(l.model)
            .args(["--host", "127.0.0.1", "--port", &port.to_string()])
            .args(["-c", &l.context.clamp(1024, 32_768).to_string()])
            .args(["-t", &threads.to_string()])
            .args(["--offline", "--no-ui"])
            // Passed in the environment so it does not show in process lists.
            .env("LLAMA_API_KEY", &key)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log))
            .creation_flags(CREATE_NO_WINDOW);
        if let Some(p) = l.projector {
            cmd.arg("--mmproj").arg(p);
        }
        let child = cmd.spawn().context("Could not start the model runtime")?;
        let job = Job::holding(&child);
        let mut server = Server {
            child,
            _job: job,
            base: format!("http://127.0.0.1:{port}"),
            key,
            model: l.model_id.to_string(),
            vision: l.projector.is_some(),
            last_used: Instant::now(),
        };
        let started = Instant::now();
        let probe = agent(Duration::from_secs(2));
        loop {
            cancel.check()?;
            if let Some(status) = server.child.try_wait()? {
                bail!(
                    "The model runtime stopped while loading ({status}). Details are in {}",
                    l.log.display()
                );
            }
            if probe
                .get(format!("{}/health", server.base))
                .call()
                .is_ok_and(|r| r.status().as_u16() == 200)
            {
                return Ok(server);
            }
            if started.elapsed() > Duration::from_secs(240) {
                bail!("The model took too long to load");
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// One question and answer. With a schema the answer is forced to match it.
    pub fn chat(
        &mut self,
        system: &str,
        user: Value,
        schema: Option<&Value>,
        max_tokens: u32,
    ) -> Result<Reply> {
        let mut body = json!({
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user},
            ],
            "temperature": 0,
            "max_tokens": max_tokens,
            // Reasoning models should answer directly.
            "chat_template_kwargs": {"enable_thinking": false},
        });
        if let Some(s) = schema {
            body["response_format"] = json!({"type": "json_object", "schema": s});
        }
        let started = Instant::now();
        let mut response = agent(Duration::from_secs(600))
            .post(format!("{}/v1/chat/completions", self.base))
            .header("Authorization", format!("Bearer {}", self.key))
            .header("Content-Type", "application/json")
            .send(serde_json::to_vec(&body)?)
            .context("The model did not answer")?;
        let text = response.body_mut().read_to_string()?;
        let v: Value = serde_json::from_str(&text)?;
        self.last_used = Instant::now();
        let content = v["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| anyhow!("The model returned no text"))?
            .to_string();
        let tokens = v["usage"]["completion_tokens"].as_u64().unwrap_or(0);
        let seconds = started.elapsed().as_secs_f64();
        Ok(Reply {
            truncated: v["choices"][0]["finish_reason"].as_str() == Some("length"),
            text: content,
            tokens,
            seconds,
            tokens_per_second: v["timings"]["predicted_per_second"]
                .as_f64()
                .unwrap_or(tokens as f64 / seconds.max(0.001)),
        })
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    pub text: String,
    pub tokens: u64,
    pub seconds: f64,
    pub tokens_per_second: f64,
    pub truncated: bool,
}

pub const SCENES: [&str; 10] = [
    "decorations", "stage", "people gathering", "ceremony", "outdoors", "landscape", "food",
    "screenshot", "document", "other",
];

/// Ask a vision model what kind of scene a small JPEG shows.
pub fn describe_scene(server: &mut Server, jpeg: &[u8]) -> Result<String> {
    if !server.vision {
        bail!("The selected model reads text only and cannot see pictures");
    }
    let schema = json!({
        "type": "object",
        "properties": {"scene": {"type": "string", "enum": SCENES}},
        "required": ["scene"],
    });
    let user = json!([
        {"type": "text", "text": "Which one word group describes this picture's scene?"},
        {"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{}", base64(jpeg))}},
    ]);
    let reply = server.chat("You label the kind of scene in a photo. Do not identify people.", user, Some(&schema), 40)?;
    let v: Value = serde_json::from_str(&reply.text)?;
    let scene = v["scene"].as_str().unwrap_or("other");
    Ok(if SCENES.contains(&scene) { scene } else { "other" }.to_string())
}

fn base64(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_known_values() {
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(b"Ma"), "TWE=");
        assert_eq!(super::base64(b"M"), "TQ==");
    }
}
