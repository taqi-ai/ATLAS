// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! What a file is (by extension) and what a location is used for (by path).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum Kind {
    Image,
    Video,
    Audio,
    Document,
    Archive,
    Installer,
    Application,
    Code,
    DiskImage,
    Data,
    Other,
}

pub const KINDS: [Kind; 11] = [
    Kind::Image,
    Kind::Video,
    Kind::Audio,
    Kind::Document,
    Kind::Archive,
    Kind::Installer,
    Kind::Application,
    Kind::Code,
    Kind::DiskImage,
    Kind::Data,
    Kind::Other,
];

impl Kind {
    pub fn of_extension(ext: &str) -> Kind {
        match ext {
            "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "heic" | "heif" | "tif" | "tiff"
            | "svg" | "raw" | "cr2" | "cr3" | "nef" | "arw" | "dng" | "orf" | "rw2" | "psd"
            | "avif" | "ico" => Kind::Image,
            "mp4" | "mkv" | "mov" | "avi" | "wmv" | "flv" | "webm" | "m4v" | "mpg" | "mpeg"
            | "3gp" | "mts" | "m2ts" | "vob" => Kind::Video,
            "mp3" | "flac" | "wav" | "aac" | "m4a" | "ogg" | "opus" | "wma" | "aiff" | "amr" => {
                Kind::Audio
            }
            "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "odp"
            | "txt" | "rtf" | "md" | "csv" | "epub" | "mobi" | "pages" | "key" | "numbers" => {
                Kind::Document
            }
            "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" | "cab" => {
                Kind::Archive
            }
            "msi" | "msix" | "msixbundle" | "appx" | "appxbundle" | "apk" | "msu" | "msp" => {
                Kind::Installer
            }
            "exe" | "dll" | "sys" | "ocx" | "cpl" | "scr" | "com" | "bat" | "cmd" | "ps1"
            | "jar" | "so" | "node" => Kind::Application,
            "rs" | "py" | "js" | "ts" | "jsx" | "tsx" | "java" | "c" | "cpp" | "h" | "hpp"
            | "cs" | "go" | "rb" | "php" | "html" | "css" | "scss" | "json" | "yaml" | "yml"
            | "toml" | "xml" | "sh" | "sql" | "kt" | "swift" | "dart" | "ipynb" | "svelte"
            | "vue" => Kind::Code,
            "iso" | "img" | "vhd" | "vhdx" | "vmdk" | "vdi" | "qcow2" | "wim" | "esd" => {
                Kind::DiskImage
            }
            "db" | "sqlite" | "mdb" | "accdb" | "dat" | "bin" | "pak" | "log" | "dmp"
            | "gguf" | "safetensors" | "onnx" | "pt" | "pth" | "ckpt" | "bak" => Kind::Data,
            _ => Kind::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Image => "Images",
            Kind::Video => "Videos",
            Kind::Audio => "Audio",
            Kind::Document => "Documents",
            Kind::Archive => "Archives",
            Kind::Installer => "Installers",
            Kind::Application => "Programs",
            Kind::Code => "Code",
            Kind::DiskImage => "Disk images",
            Kind::Data => "Data files",
            Kind::Other => "Other",
        }
    }

    pub fn from_u8(v: u8) -> Kind {
        KINDS.get(v as usize).copied().unwrap_or(Kind::Other)
    }
}

/// What a part of the drive is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum Category {
    System,
    Apps,
    AppData,
    Games,
    Projects,
    Cloud,
    Temporary,
    Media,
    Documents,
    Downloads,
    Other,
}

pub const CATEGORIES: [Category; 11] = [
    Category::System,
    Category::Apps,
    Category::AppData,
    Category::Games,
    Category::Projects,
    Category::Cloud,
    Category::Temporary,
    Category::Media,
    Category::Documents,
    Category::Downloads,
    Category::Other,
];

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::System => "Windows",
            Category::Apps => "Installed apps",
            Category::AppData => "App data",
            Category::Games => "Games",
            Category::Projects => "Projects",
            Category::Cloud => "Cloud folders",
            Category::Temporary => "Temporary files",
            Category::Media => "Photos, video, music",
            Category::Documents => "Documents",
            Category::Downloads => "Downloads",
            Category::Other => "Other files",
        }
    }

    pub fn from_u8(v: u8) -> Category {
        CATEGORIES.get(v as usize).copied().unwrap_or(Category::Other)
    }

    /// Categories that describe a whole location. Files inside keep it.
    /// The rest are refined per file by its kind.
    pub fn is_sticky(self) -> bool {
        !matches!(
            self,
            Category::Other | Category::Documents | Category::Downloads | Category::Media
        )
    }
}

/// Files whose presence marks a folder as a development project.
pub const PROJECT_MARKERS: &[&str] = &[
    ".git",
    "package.json",
    "cargo.toml",
    "pyproject.toml",
    "go.mod",
    "pom.xml",
    "build.gradle",
    "pubspec.yaml",
    "composer.json",
    "cmakelists.txt",
    ".hg",
    ".svn",
];

pub fn is_project_marker(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    PROJECT_MARKERS.contains(&n.as_str()) || n.ends_with(".sln") || n.ends_with(".uproject")
}

/// Category a folder starts, judged from its own name and parent name.
/// `at_root` is true when the folder sits directly on a drive.
pub fn category_of_dir(name: &str, parent: &str, at_root: bool) -> Option<Category> {
    let n = name.to_ascii_lowercase();
    let p = parent.to_ascii_lowercase();
    let cat = match n.as_str() {
        "windows" | "$windows.~bt" | "$windows.~ws" | "windows.old" | "recovery" | "$recycle.bin"
        | "system volume information" | "$winreagent" | "perflogs"
            if at_root =>
        {
            Category::System
        }
        "program files" | "program files (x86)" | "programdata" | "windowsapps" => Category::Apps,
        "appdata" => Category::AppData,
        "steamapps" | "steamlibrary" | "steam" | "epic games" | "xboxgames" | "riot games"
        | "gog games" | "ubisoft" | "ea games" | "wpsystem" => Category::Games,
        "node_modules" | ".venv" | "venv" | "__pycache__" => Category::Projects,
        "temp" | "tmp" | "cache" | "caches" | "crashdumps" | "d3dscache" => Category::Temporary,
        "dropbox" | "google drive" | "my drive" | "iclouddrive" => Category::Cloud,
        _ if n == "onedrive" || n.starts_with("onedrive - ") => Category::Cloud,
        "pictures" | "videos" | "music" | "dcim" | "camera roll" => Category::Media,
        "documents" => Category::Documents,
        "downloads" => Category::Downloads,
        "common" if p == "steamapps" => Category::Games,
        _ => return None,
    };
    Some(cat)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_and_locations() {
        assert_eq!(Kind::of_extension("jpg"), Kind::Image);
        assert_eq!(Kind::of_extension("vhdx"), Kind::DiskImage);
        assert_eq!(category_of_dir("Windows", "", true), Some(Category::System));
        assert_eq!(category_of_dir("Windows", "stuff", false), None);
        assert_eq!(category_of_dir("steamapps", "x", false), Some(Category::Games));
    }
}
