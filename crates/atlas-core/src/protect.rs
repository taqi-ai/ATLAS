// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Which locations may be changed. Moves and deletes ask this before acting.

use crate::classify::is_project_marker;
use crate::util::{env_dir, is_within, long_path, path_key};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Open,
    /// Other software depends on these paths. The user may unlock a folder.
    Sensitive,
    /// Never changed by this application.
    Forbidden,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Verdict {
    pub level: Level,
    pub reason: String,
    /// The folder that causes the protection.
    pub location: String,
}

impl Verdict {
    fn open() -> Verdict {
        Verdict {
            level: Level::Open,
            reason: String::new(),
            location: String::new(),
        }
    }
    pub fn is_open(&self) -> bool {
        self.level == Level::Open
    }
}

pub struct Guard {
    system_roots: Vec<(String, &'static str)>,
    user_protected: Vec<String>,
    unlocked: Vec<String>,
    markers: Mutex<HashMap<String, Option<&'static str>>>,
    /// Where each folder really leads once links are followed.
    resolved: Mutex<HashMap<String, Option<String>>>,
}

impl Guard {
    /// `protected` are folders the user locked, `unlocked` folders the user
    /// explicitly allowed although they look sensitive, `own` the app's data.
    pub fn new(protected: &[String], unlocked: &[String], own: Option<&Path>) -> Guard {
        let mut system_roots = Vec::new();
        for (var, why) in [
            ("SystemRoot", "Windows itself"),
            ("ProgramFiles", "Installed applications"),
            ("ProgramFiles(x86)", "Installed applications"),
            ("ProgramW6432", "Installed applications"),
            ("ProgramData", "Shared application data"),
        ] {
            if let Some(p) = env_dir(var) {
                system_roots.push((path_key(&p.to_string_lossy()), why));
            }
        }
        if let Some(p) = own {
            system_roots.push((path_key(&p.to_string_lossy()), "This app's own data"));
        }
        Guard {
            system_roots,
            user_protected: protected.iter().map(|p| path_key(p)).collect(),
            unlocked: unlocked.iter().map(|p| path_key(p)).collect(),
            markers: Mutex::new(HashMap::new()),
            resolved: Mutex::new(HashMap::new()),
        }
    }

    /// True when the user explicitly protected this path.
    pub fn user_locked(&self, path: &str) -> bool {
        let key = path_key(path);
        self.user_protected.iter().any(|p| is_within(&key, p))
    }

    /// Judge a file or folder path. It does not need to exist.
    ///
    /// The path is judged both as written and as it resolves, so a junction or
    /// a short 8.3 name cannot be used to reach a protected folder.
    pub fn check(&self, path: &str) -> Verdict {
        let written = path_key(path);
        let first = self.judge(&written);
        match self.resolve(&written) {
            Some(real) if real != written => {
                let second = self.judge(&real);
                if second.level > first.level {
                    second
                } else {
                    first
                }
            }
            _ => first,
        }
    }

    /// The real location of the deepest existing folder, with the rest of the
    /// path added back.
    fn resolve(&self, key: &str) -> Option<String> {
        let mut tail: Vec<&str> = Vec::new();
        let mut cur = key;
        // Start at the parent: one answer then serves every file in a folder.
        loop {
            let (parent, name) = cur.rsplit_once('\\')?;
            tail.push(name);
            cur = parent;
            let mut cache = self.resolved.lock().unwrap();
            let found = cache
                .entry(cur.to_string())
                .or_insert_with(|| {
                    // "d:" alone means the current folder on D, not its root.
                    let dir = if cur.ends_with(':') {
                        format!("{cur}\\")
                    } else {
                        cur.to_string()
                    };
                    std::fs::canonicalize(long_path(Path::new(&dir)))
                        .ok()
                        .map(|p| path_key(&p.to_string_lossy()))
                })
                .clone();
            if let Some(mut real) = found {
                for part in tail.iter().rev() {
                    real.push('\\');
                    real.push_str(part);
                }
                return Some(real);
            }
        }
    }

    fn judge(&self, key: &str) -> Verdict {
        let key = key.to_string();
        let path = key.as_str();
        if !(key.len() >= 2 && (key.as_bytes()[1] == b':' || key.starts_with(r"\\"))) {
            return verdict(Level::Forbidden, "Not a full path", path);
        }
        if key.split('\\').any(|c| c == ".." || c == ".") {
            return verdict(Level::Forbidden, "Path contains relative parts", path);
        }
        for p in &self.user_protected {
            if is_within(&key, p) {
                return verdict(Level::Forbidden, "You marked this location as protected", p);
            }
        }
        for (p, why) in &self.system_roots {
            if is_within(&key, p) {
                return verdict(Level::Forbidden, why, p);
            }
        }
        let parts: Vec<&str> = key.split('\\').collect();
        let mut prefix = String::new();
        let mut sensitive: Option<Verdict> = None;
        for (i, part) in parts.iter().enumerate() {
            if i > 0 {
                prefix.push('\\');
            }
            prefix.push_str(part);
            if i == 0 {
                continue;
            }
            let forbidden = match *part {
                "windows" | "$recycle.bin" | "system volume information" | "recovery"
                | "$winreagent" | "boot" | "efi" | "config.msi"
                    if i == 1 =>
                {
                    Some("Windows system folder")
                }
                "pagefile.sys" | "hiberfil.sys" | "swapfile.sys" | "dumpstack.log.tmp"
                    if i == 1 =>
                {
                    Some("Windows system file")
                }
                "program files" | "program files (x86)" | "programdata" => {
                    Some("Installed applications")
                }
                "windowsapps" | "wpsystem" => Some("Windows Store applications"),
                "appdata" => Some("Application settings and data"),
                _ => None,
            };
            if let Some(why) = forbidden {
                return verdict(Level::Forbidden, why, &prefix);
            }
            let by_name = match *part {
                "steamapps" | "steamlibrary" | "steam" | "epic games" | "xboxgames"
                | "riot games" | "gog games" | "gog galaxy" | "ubisoft" | "ea games" => {
                    Some("Game library managed by a game launcher")
                }
                "dropbox" | "google drive" | "my drive" | "iclouddrive" | "onedrive" => {
                    Some("Synced with a cloud service")
                }
                "node_modules" | ".git" | ".venv" | "venv" => Some("Part of a development project"),
                p if p.starts_with("onedrive - ") => Some("Synced with a cloud service"),
                p if p.len() > 1
                    && p.starts_with('.')
                    && i == 3
                    && parts.get(1) == Some(&"users") =>
                {
                    Some("Tool settings in your user folder")
                }
                _ => None,
            };
            let reason = by_name.or_else(|| self.marker(&prefix));
            if let Some(why) = reason {
                let waived = self.unlocked.iter().any(|u| is_within(u, &prefix));
                if !waived && sensitive.is_none() {
                    sensitive = Some(verdict(Level::Sensitive, why, &prefix));
                }
            }
        }
        sensitive.unwrap_or_else(Verdict::open)
    }

    /// Look inside an existing folder for signs that software owns it.
    fn marker(&self, dir: &str) -> Option<&'static str> {
        if let Some(v) = self.markers.lock().unwrap().get(dir) {
            return *v;
        }
        let mut found = None;
        let (mut exe, mut dll) = (0, 0);
        if let Ok(rd) = std::fs::read_dir(long_path(Path::new(dir))) {
            for entry in rd.flatten().take(5000) {
                let n = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if is_project_marker(&n) {
                    found = Some("Development project");
                    break;
                }
                if n == ".egstore" || n == "steam_appid.txt" || n.starts_with("goggame-") {
                    found = Some("Installed game");
                    break;
                }
                if n.ends_with(".exe") {
                    exe += 1;
                } else if n.ends_with(".dll") {
                    dll += 1;
                }
            }
        }
        if found.is_none() && exe >= 1 && dll >= 2 {
            found = Some("Looks like an installed or portable application");
        }
        self.markers.lock().unwrap().insert(dir.to_string(), found);
        found
    }
}

fn verdict(level: Level, reason: &str, location: &str) -> Verdict {
    Verdict {
        level,
        reason: reason.to_string(),
        location: location.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard() -> Guard {
        Guard::new(&[r"D:\Keep".into()], &[], None)
    }

    #[test]
    fn system_locations_are_forbidden() {
        let g = guard();
        for p in [
            r"C:\Windows\System32\a.dll",
            r"D:\Program Files\App\x",
            r"C:\Users\a\AppData\Local\x",
            r"D:\Keep\photo.jpg",
            r"C:\pagefile.sys",
            r"relative\path",
            r"D:\ok\..\Windows",
        ] {
            assert_eq!(g.check(p).level, Level::Forbidden, "{p}");
        }
    }

    #[test]
    fn games_and_cloud_are_sensitive_until_unlocked() {
        let p = r"Z:\SteamLibrary\steamapps\common\game\a.pak";
        assert_eq!(guard().check(p).level, Level::Sensitive);
        assert_eq!(
            guard().check(r"Z:\Users\a\OneDrive\x.docx").level,
            Level::Sensitive
        );
        let unlocked = Guard::new(&[], &[r"Z:\SteamLibrary\steamapps\common".into()], None);
        assert_eq!(unlocked.check(p).level, Level::Open);
        assert_eq!(guard().check(r"Z:\Photos\a.jpg").level, Level::Open);
    }

    #[test]
    fn a_junction_cannot_reach_a_protected_folder() {
        let d = crate::util::test_dir();
        let base = d.path().to_string_lossy().into_owned();
        std::fs::create_dir_all(d.path().join("vault")).unwrap();
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(d.path().join("door"))
            .arg(d.path().join("vault"))
            .output()
            .unwrap();
        assert!(made.status.success());
        let g = Guard::new(&[format!(r"{base}\vault")], &[base.clone()], None);
        assert_eq!(g.check(&format!(r"{base}\door\new\file.txt")).level, Level::Forbidden);
        assert_eq!(g.check(&format!(r"{base}\elsewhere\file.txt")).level, Level::Open);
    }

    #[test]
    fn project_markers_protect_a_folder() {
        let d = crate::util::test_dir();
        let base = d.path().to_string_lossy().into_owned();
        std::fs::create_dir_all(d.path().join("proj/assets")).unwrap();
        std::fs::write(d.path().join("proj/Cargo.toml"), b"").unwrap();
        let g = Guard::new(&[], &[base.clone()], None);
        assert_eq!(g.check(&format!(r"{base}\proj\assets\a.png")).level, Level::Sensitive);
        assert_eq!(g.check(&format!(r"{base}\loose.png")).level, Level::Open);
    }
}
