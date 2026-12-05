//! The device profiles (`load.profile`, #830): for each kind of device, the files a load needs and the settings that
//! are fastest there without changing the output. One table, read by `ggtts_load::profile`, which picks a profile for
//! `auto` from the platform and applies the chosen one's settings to what the caller left unset. A front end never
//! carries its own copy.
//!
//! A profile may set only options whose output is byte-identical, or that are known not to change quality (#830 AC6).
//! The thread count is one: the codes and samples do not depend on it.

use crate::{Pinned, QWEN3_TTS, QWEN3_TTS_CODEC_LITERT};

/// How a profile sets `load.threads` when it is unset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Threads {
    /// This many.
    Fixed(i32),
    /// The machine's performance cores (its physical cores when it has no efficiency cores, or when the platform does
    /// not say which are which), at most `cap`, and never more than the CPUs the process may use.
    PerformanceCores { cap: i32 },
}

/// One profile.
#[derive(Debug)]
pub struct Profile {
    /// What `load.profile` names it by.
    pub name: &'static str,
    /// When `auto` picks it.
    pub picked_when: &'static str,
    /// The files it renders with, by pin. A file a load already has, or was given as a path, is not fetched again.
    pub files: &'static [&'static Pinned],
    /// `load.threads` when unset.
    pub threads: Threads,
    /// `load.device` when unset; `None` leaves the engine's default (cpu).
    pub device: Option<&'static str>,
    /// Whether `render.scheduler` `auto` runs `batched` under this profile, where the read and the engine allow it
    /// (#885). Batched is identity class `distribution`: a batched chunk may be a different draw from the same
    /// distribution (on the Fold5 its audio matched overlapped's on 10 of 11 story renders).
    pub auto_batches: bool,
    /// Where each setting comes from, for the options page and the timing report.
    pub measured: &'static str,
}

const TALKER: &Pinned = &QWEN3_TTS.files[0];
const CODEC: &Pinned = &QWEN3_TTS.files[1];

/// Every profile, in the order `auto` considers them.
pub const PROFILES: &[Profile] = &[
    Profile {
        name: "android-gpu",
        picked_when: "an Android build with LiteRT",
        files: &[TALKER, CODEC, &QWEN3_TTS_CODEC_LITERT],
        threads: Threads::Fixed(4),
        device: None,
        auto_batches: true,
        measured:
            "Galaxy Tab S9: 4 threads fastest, 8 twice as slow; LiteRT fp16 GPU decode RTF about 1.0 against ggml's \
                   2.1. Galaxy Z Fold5 story: batched RTF 1.13 against overlapped 1.49 (1.7B q4_0), 0.57 against \
                   1.01 (0.6B q8_0)",
    },
    Profile {
        name: "android-cpu",
        picked_when: "an Android build without LiteRT",
        files: &[TALKER, CODEC],
        threads: Threads::Fixed(4),
        device: None,
        auto_batches: true,
        measured: "Galaxy Tab S9: 4 threads fastest, 8 twice as slow; batched as android-gpu (the same CPU talker)",
    },
    Profile {
        name: "desktop-cuda",
        picked_when: "load.device cuda, in a CUDA build",
        files: &[TALKER, CODEC],
        threads: Threads::Fixed(4),
        device: Some("cuda"),
        auto_batches: false,
        measured: "a desktop NVIDIA GPU: RTF 0.47 on a story and 0.13 on lines",
    },
    Profile {
        name: "desktop-cpu",
        picked_when: "any other build",
        files: &[TALKER, CODEC],
        threads: Threads::PerformanceCores { cap: 8 },
        device: None,
        auto_batches: false,
        measured:
            "i9-12900K (8 P + 8 E cores): line RTF 1.31 at 4 threads, 0.88 at 8, 0.87 at 16; story 0.71, 0.61, 0.61",
    },
];

/// `load.profile`'s values: `auto`, then each profile's name.
pub const PROFILE_NAMES: &[&str] = &["auto", "android-gpu", "android-cpu", "desktop-cuda", "desktop-cpu"];

/// The profile named `name`; `None` for `auto` or a name that is not one.
pub fn profile(name: &str) -> Option<&'static Profile> {
    PROFILES.iter().find(|p| p.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_are_auto_and_the_profiles() {
        let names: Vec<&str> = std::iter::once("auto").chain(PROFILES.iter().map(|p| p.name)).collect();
        assert_eq!(names, PROFILE_NAMES);
        assert!(profile("auto").is_none());
        assert!(PROFILES
            .iter()
            .all(|p| profile(p.name).is_some_and(|q| q.name == p.name)));
    }

    #[test]
    fn every_profile_has_the_default_talker_and_codec_and_only_android_gpu_the_litert_export() {
        for p in PROFILES {
            assert!(p.files.contains(&TALKER) && p.files.contains(&CODEC), "{}", p.name);
            assert_eq!(
                p.files.contains(&&QWEN3_TTS_CODEC_LITERT),
                p.name == "android-gpu",
                "{}",
                p.name
            );
        }
    }

    /// #885: `auto` batches under the Android profiles and nowhere else (the desktop stays overlapped).
    #[test]
    fn auto_batches_under_the_android_profiles_only() {
        let batching: Vec<&str> = PROFILES.iter().filter(|p| p.auto_batches).map(|p| p.name).collect();
        assert_eq!(batching, ["android-gpu", "android-cpu"]);
    }
}
