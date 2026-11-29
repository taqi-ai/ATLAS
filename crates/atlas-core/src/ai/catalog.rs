// SPDX-License-Identifier: GPL-3.0-only
// Copyright 2026 Taqi (KRNELL). Additional terms under GPL section 7: see NOTICE.md.
//! Models and the runtime the app knows how to fetch. Sizes, checksums and
//! licences were read from the publishers' pages on 29 November 2026. Each URL
//! is pinned to a revision.

use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    pub name: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    /// Reads instructions written in everyday language.
    pub instructions: bool,
    /// Can turn a description into an event plan.
    pub planning: bool,
    /// Can look at pictures.
    pub images: bool,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
    pub publisher: &'static str,
    pub license: &'static str,
    pub page: &'static str,
    pub summary: &'static str,
    pub capabilities: Capabilities,
    /// Estimated memory in use while loaded.
    pub ram_bytes: u64,
    pub model: File,
    /// The part that lets a model see pictures.
    pub projector: Option<File>,
}

const GB: u64 = 1 << 30;

pub const MODELS: &[Model] = &[
    Model {
        id: "qwen2.5-0.5b",
        name: "Qwen2.5 0.5B Instruct",
        publisher: "Qwen",
        license: "Apache-2.0",
        page: "https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF",
        summary: "The smallest option. Fast on a CPU, but it misreads complicated descriptions more often. Text only.",
        capabilities: Capabilities { instructions: true, planning: true, images: false },
        ram_bytes: GB,
        model: File {
            name: "qwen2.5-0.5b-instruct-q4_k_m.gguf",
            url: "https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/resolve/9217f5db79a29953eb74d5343926648285ec7e67/qwen2.5-0.5b-instruct-q4_k_m.gguf",
            size: 491_400_032,
            sha256: "74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db",
        },
        projector: None,
    },
    Model {
        id: "qwen2.5-1.5b",
        name: "Qwen2.5 1.5B Instruct",
        publisher: "Qwen",
        license: "Apache-2.0",
        page: "https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF",
        summary: "A reasonable choice for a PC with 8 GB of memory. Text only.",
        capabilities: Capabilities { instructions: true, planning: true, images: false },
        ram_bytes: 2 * GB,
        model: File {
            name: "qwen2.5-1.5b-instruct-q4_k_m.gguf",
            url: "https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/91cad51170dc346986eccefdc2dd33a9da36ead9/qwen2.5-1.5b-instruct-q4_k_m.gguf",
            size: 1_117_320_736,
            sha256: "6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e",
        },
        projector: None,
    },
    Model {
        id: "qwen3-4b",
        name: "Qwen3 4B",
        publisher: "Qwen",
        license: "Apache-2.0",
        page: "https://huggingface.co/Qwen/Qwen3-4B-GGUF",
        summary: "Understands longer descriptions better. Wants 12 GB of memory or more and is slower on a CPU. Text only.",
        capabilities: Capabilities { instructions: true, planning: true, images: false },
        ram_bytes: 4 * GB,
        model: File {
            name: "Qwen3-4B-Q4_K_M.gguf",
            url: "https://huggingface.co/Qwen/Qwen3-4B-GGUF/resolve/bc640142c66e1fdd12af0bd68f40445458f3869b/Qwen3-4B-Q4_K_M.gguf",
            size: 2_497_280_256,
            sha256: "7485fe6f11af29433bc51cab58009521f205840f5b4ae3a32fa7f92e8534fdf5",
        },
        projector: None,
    },
    Model {
        id: "smolvlm-500m",
        name: "SmolVLM 500M Instruct",
        publisher: "Hugging Face (GGUF by ggml-org)",
        license: "Apache-2.0",
        page: "https://huggingface.co/ggml-org/SmolVLM-500M-Instruct-GGUF",
        summary: "Looks at single pictures and describes the kind of scene. Rough, and not used to name people or events.",
        capabilities: Capabilities { instructions: true, planning: false, images: true },
        ram_bytes: GB + GB / 2,
        model: File {
            name: "SmolVLM-500M-Instruct-Q8_0.gguf",
            url: "https://huggingface.co/ggml-org/SmolVLM-500M-Instruct-GGUF/resolve/72e986006ef53e37cdd3f6d4241c90b0f01df376/SmolVLM-500M-Instruct-Q8_0.gguf",
            size: 436_806_912,
            sha256: "9d4612de6a42214499e301494a3ecc2be0abdd9de44e663bda63f1152fad1bf4",
        },
        projector: Some(File {
            name: "mmproj-SmolVLM-500M-Instruct-Q8_0.gguf",
            url: "https://huggingface.co/ggml-org/SmolVLM-500M-Instruct-GGUF/resolve/72e986006ef53e37cdd3f6d4241c90b0f01df376/mmproj-SmolVLM-500M-Instruct-Q8_0.gguf",
            size: 108_783_360,
            sha256: "d1eb8b6b23979205fdf63703ed10f788131a3f812c7b1f72e0119d5d81295150",
        }),
    },
];

pub const RUNTIME_VERSION: &str = "b12835";
/// llama.cpp, MIT licence, CPU build for 64-bit Windows.
pub const RUNTIME: File = File {
    name: "llama-b12835-bin-win-cpu-x64.zip",
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b12835/llama-b12835-bin-win-cpu-x64.zip",
    size: 25_372_411,
    sha256: "be1493ce6ea53672105edf5a821ea2dc7c812a8e596e1aa31347313699afb3e7",
};

pub fn model(id: &str) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.id == id)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Fit {
    /// good | tight | no
    pub verdict: String,
    pub explanation: String,
}

/// Whether this computer can reasonably run a model of the given memory use.
pub fn fit(ram_bytes: u64, total: u64, available: u64) -> Fit {
    let gb = |b: u64| format!("{:.1} GB", b as f64 / GB as f64);
    let (verdict, explanation) = if total < ram_bytes + 2 * GB + GB / 2 {
        (
            "no",
            format!(
                "Needs about {} on top of Windows. This PC has {} in total. Everything except AI still works.",
                gb(ram_bytes),
                gb(total)
            ),
        )
    } else if available < ram_bytes + GB / 2 {
        (
            "tight",
            format!(
                "Needs about {} and only {} is free now. Close some programs first.",
                gb(ram_bytes),
                gb(available)
            ),
        )
    } else {
        ("good", format!("Needs about {}. {} is free.", gb(ram_bytes), gb(available)))
    };
    Fit {
        verdict: verdict.into(),
        explanation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_entries_are_well_formed() {
        let files = MODELS
            .iter()
            .flat_map(|m| std::iter::once(m.model).chain(m.projector))
            .chain(std::iter::once(RUNTIME));
        for f in files {
            assert_eq!(f.sha256.len(), 64, "{}", f.name);
            assert!(f.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{}", f.name);
            assert!(f.url.starts_with("https://") && f.url.ends_with(f.name), "{}", f.name);
        }
        assert_eq!(fit(4 * GB, 4 * GB, 2 * GB).verdict, "no");
        assert_eq!(fit(GB, 8 * GB, GB).verdict, "tight");
        assert_eq!(fit(GB, 8 * GB, 5 * GB).verdict, "good");
    }
}
