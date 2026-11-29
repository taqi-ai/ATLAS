// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! User preferences and the location of the app's own data.

use crate::scan::Performance;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub theme: String,
    pub language: String,
    pub performance: Performance,
    /// Drive roots the user left out of scans.
    pub excluded_drives: Vec<String>,
    pub excluded_folders: Vec<String>,
    pub protected: Vec<String>,
    pub unlocked: Vec<String>,
    /// automatic | guided | manual
    pub organise_mode: String,
    pub destination: String,
    pub templates: Vec<crate::organize::Template>,
    /// Cleanup rule ids the user allows Smart Clean to use.
    pub smart_clean_rules: Vec<String>,
    /// Delete temporary files outright so space is freed immediately.
    pub clean_permanently: bool,
    pub duplicate_min_bytes: u64,
    pub watched: Vec<Watch>,
    pub thumbnail_cache_mb: u64,
    /// Show pictures in place of colour blocks and icons while exploring.
    pub show_thumbnails: bool,
    pub ai: AiSettings,
}

/// A folder kept tidy while the app is open.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Watch {
    pub folder: String,
    pub template: String,
    pub destination: String,
    /// Move confident matches without asking. Off means only notify.
    pub automatic: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AiSettings {
    pub enabled: bool,
    pub model: String,
    /// Model files the user already had, referenced where they are.
    pub imported: Vec<String>,
    /// 0 chooses automatically.
    pub threads: usize,
    pub context_size: u32,
    pub idle_unload_seconds: u64,
}

impl Default for AiSettings {
    fn default() -> Self {
        AiSettings {
            enabled: false,
            model: String::new(),
            imported: vec![],
            threads: 0,
            context_size: 4096,
            idle_unload_seconds: 180,
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: "system".into(),
            language: "en".into(),
            performance: Performance::Balanced,
            excluded_drives: vec![],
            excluded_folders: vec![],
            protected: vec![],
            unlocked: vec![],
            organise_mode: "guided".into(),
            destination: String::new(),
            templates: vec![],
            smart_clean_rules: crate::cleanup::default_smart_rules(),
            clean_permanently: false,
            duplicate_min_bytes: 1024 * 1024,
            watched: vec![],
            thumbnail_cache_mb: 512,
            show_thumbnails: true,
            ai: AiSettings::default(),
        }
    }
}

/// Must match `identifier` in the app's `tauri.conf.json`.
pub const APP_ID: &str = "app.krnell.atlas";

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub root: PathBuf,
    pub portable: bool,
}

impl AppPaths {
    pub fn at(root: impl Into<PathBuf>) -> std::io::Result<AppPaths> {
        let p = AppPaths {
            root: root.into(),
            portable: false,
        };
        p.create()?;
        Ok(p)
    }

    /// Portable when a `data` folder or `portable.txt` sits beside the program.
    pub fn discover() -> std::io::Result<AppPaths> {
        if let Some(p) = crate::util::env_dir("ATLAS_DATA") {
            return AppPaths::at(p);
        }
        if let Some(dir) = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf))
        {
            if dir.join("data").is_dir() || dir.join("portable.txt").is_file() {
                let p = AppPaths {
                    root: dir.join("data"),
                    portable: true,
                };
                if p.create().is_ok() {
                    return Ok(p);
                }
            }
        }
        let base = crate::util::env_dir("LOCALAPPDATA")
            .ok_or_else(|| std::io::Error::other("LOCALAPPDATA is not set"))?;
        // Named after the app's identifier, apart from the folder the
        // installer puts the program in. The uninstaller's "delete the
        // application data" choice removes exactly this folder.
        AppPaths::at(base.join(APP_ID))
    }

    fn create(&self) -> std::io::Result<()> {
        for d in [self.scans(), self.thumbs(), self.models(), self.runtime()] {
            std::fs::create_dir_all(d)?;
        }
        Ok(())
    }

    pub fn database(&self) -> PathBuf {
        self.root.join("atlas.db")
    }
    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }
    pub fn scans(&self) -> PathBuf {
        self.root.join("scans")
    }
    pub fn thumbs(&self) -> PathBuf {
        self.root.join("thumbnails")
    }
    pub fn models(&self) -> PathBuf {
        self.root.join("models")
    }
    pub fn runtime(&self) -> PathBuf {
        self.root.join("runtime")
    }
    pub fn snapshot_for(&self, root: &str) -> PathBuf {
        let h = blake3::hash(crate::util::path_key(root).as_bytes()).to_hex();
        self.scans().join(format!("{}.atlastree", &h[..16]))
    }

    pub fn load_settings(&self) -> Settings {
        let file = self.settings_file();
        match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                // Keep the unreadable file so nothing the user set is lost.
                let _ = std::fs::copy(&file, file.with_extension("json.damaged"));
                Settings::default()
            }),
            Err(_) => Settings::default(),
        }
    }

    pub fn save_settings(&self, s: &Settings) -> anyhow::Result<()> {
        let tmp = self.settings_file().with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(s)?)?;
        std::fs::rename(tmp, self.settings_file())?;
        Ok(())
    }

    /// Held by whoever is changing files, in this process or another, so the
    /// app and the command line never run changes or crash recovery at once.
    /// Windows releases it if the holder dies.
    pub fn lock_changes(&self) -> anyhow::Result<std::fs::File> {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .share_mode(0)
            .open(self.root.join("changes.lock"))
            .map_err(|_| {
                anyhow::anyhow!("Another change is still running. Wait for it to finish")
            })
    }

    pub fn guard(&self, s: &Settings) -> crate::protect::Guard {
        crate::protect::Guard::new(&s.protected, &s.unlocked, Some(&self.root))
    }
}
