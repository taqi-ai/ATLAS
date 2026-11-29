// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Plain-language answers to "what is this?". Rules, not a model. Every answer
//! says what was observed, what is inferred and how sure it is.

use crate::classify::{Category, Kind};
use crate::protect::{Guard, Level};
use crate::tree::{Tree, FLAG_DENIED, FLAG_LINK};
use crate::util::{extension_of, human_size, path_key};
use crate::winfs;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Confidence {
    High,
    Medium,
    Low,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Advice {
    Keep,
    /// The user's own data: only they can judge.
    YourCall,
    /// Rebuildable, remove it the way described.
    SafeToRemove,
    /// Use a Windows or application setting instead of deleting the file.
    UseSettings,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Explanation {
    pub path: String,
    pub name: String,
    pub is_folder: bool,
    pub size: u64,
    pub what: String,
    pub why_large: String,
    pub if_deleted: String,
    pub recommendation: String,
    pub advice: Advice,
    pub confidence: Confidence,
    /// Things read from the drive.
    pub facts: Vec<String>,
    pub protection: String,
}

struct Known {
    what: &'static str,
    why_large: &'static str,
    if_deleted: &'static str,
    recommendation: &'static str,
    advice: Advice,
    confidence: Confidence,
}

macro_rules! known {
    ($c:ident, $a:ident, $what:expr, $why:expr, $del:expr, $rec:expr) => {
        Some(Known {
            what: $what,
            why_large: $why,
            if_deleted: $del,
            recommendation: $rec,
            advice: Advice::$a,
            confidence: Confidence::$c,
        })
    };
}

fn lookup(path: &str, name: &str, is_dir: bool) -> Option<Known> {
    let n = name.to_lowercase();
    let p = path_key(path);
    let ext = extension_of(&n);
    let at_root = p.matches('\\').count() == 1;
    let has = |s: &str| p.contains(s);
    if at_root {
        match n.as_str() {
            "pagefile.sys" => return known!(High, UseSettings,
                "The Windows page file. Windows uses it as extra memory when RAM is full.",
                "Windows sizes it from your RAM and how much memory programs ask for.",
                "Windows will not let you delete it while running. Without a page file, programs can crash when memory runs out.",
                "Leave it. To resize it, use System > About > Advanced system settings > Performance."),
            "hiberfil.sys" => return known!(High, UseSettings,
                "The hibernation file. Windows saves the contents of memory here to hibernate and to start quickly.",
                "It is a large share of your installed RAM.",
                "Hibernation and Fast Startup stop working. It cannot be deleted directly.",
                "Keep it if you use hibernate. An administrator can turn it off with the command powercfg /hibernate off."),
            "swapfile.sys" => return known!(High, Keep,
                "A small Windows swap file used by Store apps.",
                "It is usually small.",
                "Windows manages it and will not let you delete it.",
                "Leave it."),
            "$recycle.bin" => return known!(High, UseSettings,
                "The Recycle Bin for this drive.",
                "It holds files you deleted that can still be restored.",
                "Emptying it removes those files permanently.",
                "Open the Recycle Bin, check what is there, then empty it from Windows."),
            "system volume information" => return known!(High, Keep,
                "Restore points and indexing data kept by Windows.",
                "System Restore snapshots can take many gigabytes.",
                "You may lose the ability to roll back a broken update.",
                "Leave it. Change its size in System Protection settings."),
            "windows.old" => return known!(High, UseSettings,
                "A copy of your previous Windows installation, kept after an upgrade.",
                "It holds the old system and some old program files.",
                "You can no longer return to the previous Windows version.",
                "Remove it with Settings > System > Storage > Temporary files."),
            "windows" => return known!(High, Keep,
                "Windows itself.",
                "System files, drivers, updates and the component store.",
                "The computer would stop working.",
                "Keep it. Use Windows Storage settings to remove old update files."),
            "perflogs" => return known!(High, Keep, "Performance logs written by Windows.",
                "It is usually small.", "Old performance logs are lost.", "Leave it."),
            _ => {}
        }
    }
    if n == "winsxs" && has(r"\windows\") {
        return known!(High, Keep,
            "The Windows component store, used to install updates and repair Windows.",
            "It keeps several versions of system parts. Many files are hard links, so Explorer overstates its size.",
            "Windows updates and repairs would fail.",
            "Never delete it by hand. Windows Storage settings can clean old update components.");
    }
    if (ext == "vhdx" || ext == "vhd") && (has("docker") ) {
        return known!(Medium, UseSettings,
            "Probably the virtual disk Docker Desktop uses for images, containers and volumes.",
            "Downloaded images and build caches accumulate. The disk file does not shrink by itself.",
            "You would lose containers, images and any data stored in Docker volumes.",
            "Keep it. Free space from inside Docker, for example with docker system prune after checking what it removes.");
    }
    if ext == "vhdx" && (n == "ext4.vhdx" || n.contains("ubuntu") || has(r"\wsl\") || has("canonicalgroup")) {
        return known!(Medium, Keep,
            "Probably a virtual hard drive used by Windows Subsystem for Linux. It holds a Linux system and its files.",
            "Linux software, downloaded packages and development files. The file grows and does not shrink by itself.",
            "You could lose that Linux environment and everything in it.",
            "Keep it unless you no longer use the Linux environment and have backed up anything important.");
    }
    match ext.as_str() {
        "vhd" | "vhdx" | "vmdk" | "vdi" | "qcow2" => return known!(Medium, YourCall,
            "A virtual hard disk, normally used by a virtual machine.",
            "It contains a whole operating system and its files.",
            "The virtual machine that uses it would lose its disk.",
            "Check your virtual machine software first. Delete it from there if you no longer need the machine."),
        "iso" | "img" => return known!(Medium, YourCall,
            "A disc image, often an operating system or software installer.",
            "It is a complete copy of a disc.",
            "You would need to download or create it again.",
            "Remove it if you have finished installing from it and can get it again."),
        "wim" | "esd" => return known!(Medium, YourCall,
            "A Windows installation image.",
            "It contains a compressed copy of Windows.",
            "Recovery or setup tools that rely on it would stop working.",
            "Keep it if it is part of a recovery folder."),
        "gguf" | "safetensors" | "ckpt" => return known!(High, YourCall,
            "An AI model file used by local AI software.",
            "Model weights are large by nature.",
            "The software that uses it would need to download it again.",
            "Remove it from the application that downloaded it if you no longer use that model."),
        "dmp" | "mdmp" => return known!(High, SafeToRemove,
            "A crash dump: a snapshot of memory saved when something crashed.",
            "It can contain much of a program's memory.",
            "You cannot investigate that crash later.",
            "Safe to remove unless you are diagnosing the crash."),
        "pst" | "ost" => return known!(High, Keep,
            "An Outlook mailbox file.",
            "It stores email and attachments.",
            "A .pst may be the only copy of old mail. An .ost is rebuilt from the server.",
            "Keep it unless you are certain the mail exists elsewhere."),
        _ => {}
    }
    if is_dir {
        match n.as_str() {
            "node_modules" => return known!(High, YourCall,
                "Packages downloaded for a JavaScript project.",
                "Every dependency of the project, often tens of thousands of files.",
                "The project stops running until you install the packages again.",
                "Safe to rebuild with npm install if the project has its package file. Leave active projects alone."),
            "target" if has("cargo") || p.matches('\\').count() > 1 => return known!(Low, YourCall,
                "Possibly build output of a Rust or Java project.",
                "Compiled files from earlier builds.",
                "The next build takes longer.",
                "Check that it sits next to a Cargo.toml or pom.xml before removing it."),
            "steamapps" => return known!(High, Keep,
                "Your Steam game library.",
                "Installed games and their updates.",
                "Games would need to be downloaded again, and some saves could be lost.",
                "Uninstall or move games from inside Steam."),
            "winsat" => {}
            "appdata" => return known!(High, Keep,
                "Settings and data for the programs you use.",
                "Browser profiles, caches, chat history and app databases live here.",
                "Programs would lose settings, sign-ins or data.",
                "Do not delete folders here by hand. Use Clean Up for the caches that are safe."),
            "windowsapps" | "wpsystem" => return known!(High, Keep,
                "Apps and games installed from the Microsoft Store or Xbox app.",
                "Installed software.",
                "The apps would break.",
                "Uninstall or move them in Settings > Apps."),
            ".ollama" | "lmstudio" | ".lmstudio" => return known!(Medium, YourCall,
                "Data for a local AI tool, probably including downloaded models.",
                "AI models are several gigabytes each.",
                "Models would need to be downloaded again.",
                "Remove unused models from inside that tool."),
            "mobilesync" => return known!(Medium, Keep,
                "Backups of an iPhone or iPad made by Apple software.",
                "Each backup holds a device's data.",
                "You lose that backup.",
                "Manage backups in Apple Devices or iTunes."),
            _ => {}
        }
    }
    if ext == "msi" && has(r"\windows\installer") {
        return known!(High, Keep,
            "A saved installer that Windows needs to repair or uninstall a program.",
            "It contains the program's setup data.",
            "That program may fail to update or uninstall.",
            "Leave it.");
    }
    None
}

fn generic(kind: Kind, category: Category, is_dir: bool) -> Known {
    use Advice::*;
    use Confidence::*;
    let k = |what, why_large, if_deleted, recommendation, advice, confidence| Known {
        what,
        why_large,
        if_deleted,
        recommendation,
        advice,
        confidence,
    };
    match category {
        Category::System => k("Part of Windows.", "System files.", "Windows could stop working.", "Keep it.", Keep, Medium),
        Category::Apps => k("Part of an installed program.", "Program files and resources.", "The program could stop working.", "Uninstall the program from Settings > Apps instead.", UseSettings, Medium),
        Category::Games => k("Part of a game installation.", "Games ship large artwork, audio and video.", "The game could stop working or lose progress.", "Uninstall or move it from its game launcher.", UseSettings, Medium),
        Category::AppData => k("Data belonging to a program.", "Caches, databases and downloads kept by the program.", "The program could lose settings or data.", "Leave it unless the program offers to clear it.", Keep, Low),
        Category::Projects => k("Part of a development project.", "Source code, dependencies or build output.", "You could lose work.", "Manage it with your development tools.", Keep, Medium),
        Category::Cloud => k("A file in a folder synced with a cloud service.", "It is your data, mirrored to the cloud.", "Deleting it here usually deletes it in the cloud too.", "Manage it with the cloud app.", YourCall, Medium),
        Category::Temporary => k("Temporary or cached data.", "Programs keep copies to work faster.", "It is normally recreated.", "Use Clean Up, which only removes what meets a safety rule.", UseSettings, Medium),
        _ => {
            if is_dir {
                return k("A folder of your files.", "The size comes from what is inside.", "Everything inside would be removed.", "Open it and look before deciding.", YourCall, Low);
            }
            match kind {
                Kind::Image => k("A picture.", "High-resolution and RAW photos are large.", "The picture is gone unless you have another copy.", "Keep anything personal. Check the duplicates view for extra copies.", YourCall, High),
                Kind::Video => k("A video.", "Video takes more space than almost anything else, especially at high resolution.", "The video is gone unless you have another copy.", "Watch it before deciding. You can move it into a Videos library.", YourCall, High),
                Kind::Audio => k("An audio file.", "Lossless and long recordings are large.", "The recording is gone unless you have another copy.", "Your decision.", YourCall, High),
                Kind::Document => k("A document.", "Embedded pictures make documents large.", "The document is gone unless you have another copy.", "Keep it if you are unsure.", YourCall, High),
                Kind::Archive => k("A compressed archive that holds other files.", "It contains everything packed into it.", "You lose the contents unless they were extracted or are downloadable.", "Open it to check before deciding.", YourCall, Medium),
                Kind::Installer => k("A program installer.", "It carries the whole program.", "You would need to download it again.", "Usually safe to remove once the program is installed.", YourCall, Medium),
                Kind::Application => k("A program file.", "Program code and bundled resources.", "A program that uses it may stop working.", "Leave it unless you know what it belongs to.", Keep, Low),
                _ => k("The purpose of this file is not known.", "Not enough information.", "Unknown. Something may depend on it.", "Keep it until you know what created it.", Keep, Low),
            }
        }
    }
}

pub fn explain(tree: &Tree, id: u32, guard: &Guard) -> Option<Explanation> {
    let n = tree.node(id)?;
    let path = tree.path(id);
    let is_dir = n.is_dir();
    let k = lookup(&path, &n.name, is_dir).unwrap_or_else(|| {
        generic(n.kind(), n.effective_category(), is_dir)
    });
    let mut facts = vec![format!("Takes {} on disk", human_size(n.allocated))];
    if n.size > n.allocated + n.allocated / 10 {
        facts.push(format!(
            "Its listed size is {}, more than it occupies",
            human_size(n.size)
        ));
    }
    if is_dir {
        let s = |count: u32| if count == 1 { "" } else { "s" };
        facts.push(if n.dirs == 0 {
            format!("Contains {} file{}", n.files, s(n.files))
        } else {
            format!(
                "Contains {} file{} in {} sub-folder{}",
                n.files,
                s(n.files),
                n.dirs,
                s(n.dirs)
            )
        });
        let (kinds, _) = tree.breakdown(id);
        if let Some(top) = kinds
            .first()
            .filter(|k| n.allocated > 0 && k.key != "other")
        {
            facts.push(format!(
                "{}% of it is {}",
                (top.bytes as f64 / n.allocated as f64 * 100.0).round(),
                top.label.to_lowercase()
            ));
        }
    }
    if n.modified > 0 {
        if let Some(d) = chrono::DateTime::from_timestamp(n.modified, 0) {
            facts.push(format!(
                "Last changed {}",
                d.with_timezone(&chrono::Local).format("%e %B %Y").to_string().trim()
            ));
        }
    }
    if winfs::is_cloud_only(n.attributes) {
        facts.push("Stored in the cloud, not on this drive".into());
    }
    if n.flags & FLAG_DENIED != 0 {
        facts.push("Windows did not allow its contents to be listed".into());
    }
    if n.flags & FLAG_LINK != 0 {
        facts.push("A link to another location; it takes no space itself".into());
    }
    let v = guard.check(&path);
    let protection = match v.level {
        Level::Open => String::new(),
        Level::Sensitive => format!("Left alone unless you unlock it: {}", v.reason),
        Level::Forbidden => format!("Never changed by this app: {}", v.reason),
    };
    Some(Explanation {
        name: n.name.to_string(),
        is_folder: is_dir,
        size: n.allocated,
        what: k.what.into(),
        why_large: k.why_large.into(),
        if_deleted: k.if_deleted.into(),
        recommendation: k.recommendation.into(),
        advice: k.advice,
        confidence: k.confidence,
        facts,
        protection,
        path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_files_are_described_and_unknown_ones_admit_it() {
        let w = lookup(r"C:\x\wsl\ext4.vhdx", "ext4.vhdx", false).unwrap();
        assert!(w.what.contains("Linux") && w.advice == Advice::Keep);
        assert!(lookup(r"C:\pagefile.sys", "pagefile.sys", false).is_some());
        assert!(lookup(r"D:\a\b\pagefile.sys", "pagefile.sys", false).is_none());
        let g = generic(Kind::Other, Category::Other, false);
        assert_eq!(g.confidence, Confidence::Low);
    }
}
