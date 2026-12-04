//! `load.profile` (#830): the one step that picks a device profile for `auto`, from the platform, and applies the
//! chosen profile's settings ([`ggtts_models::profiles`]) to what the caller left unset. Every front end runs it,
//! through [`crate::resolve`] or, for `ggtts-render`, its own model resolution, before anything is loaded. An option
//! given explicitly always wins: the profile fills only what is unset.

use ggtts_core::options::Load;
use ggtts_models::profiles::{self, Profile, Threads};

/// What `auto` reads about the platform, and what the timing report records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// The target OS, as Rust names it (`windows`, `linux`, `android`, `macos`).
    pub os: &'static str,
    /// An Android build with LiteRT ([`crate::android_litert`]).
    pub android_litert: bool,
    /// A build with the CUDA backend ([`crate::cuda_built`]).
    pub cuda_built: bool,
    /// The performance cores, where the platform says which cores they are (Linux's `cpu_core` PMU on a hybrid part);
    /// `None` where it does not.
    pub performance_cores: Option<usize>,
    /// The physical cores.
    pub physical_cores: usize,
    /// The CPUs this process may use.
    pub allowed_cpus: usize,
}

impl Facts {
    /// This process's platform.
    pub fn read() -> Facts {
        #[cfg(feature = "plant")]
        if let Some(f) = plant::facts() {
            return f;
        }
        Facts {
            os: std::env::consts::OS,
            android_litert: crate::android_litert(),
            cuda_built: crate::cuda_built(),
            performance_cores: performance_cores(),
            physical_cores: num_cpus::get_physical(),
            allowed_cpus: std::thread::available_parallelism().map_or(1, |n| n.get()),
        }
    }

    /// The facts as the timing report records them.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "os": self.os,
            "android_litert": self.android_litert,
            "cuda_built": self.cuda_built,
            "performance_cores": self.performance_cores,
            "physical_cores": self.physical_cores,
            "allowed_cpus": self.allowed_cpus,
        })
    }
}

/// On Linux a hybrid Intel part has a `cpu_core` PMU listing its performance cores' CPUs (`0-15` on an i9-12900K,
/// two per core with hyper-threading). Counted as cores: the CPUs it lists, halved when the part has twice as many
/// logical CPUs as physical cores. Elsewhere, and on a part without one, `None`.
fn performance_cores() -> Option<usize> {
    if !cfg!(any(target_os = "linux", target_os = "android")) {
        return None;
    }
    let list = std::fs::read_to_string("/sys/devices/cpu_core/cpus").ok()?;
    let cpus = count_cpu_list(list.trim())?;
    let smt = num_cpus::get() >= 2 * num_cpus::get_physical();
    Some(if smt { cpus.div_ceil(2) } else { cpus })
}

/// The CPUs in a kernel CPU list (`0-15,20,22-23`).
fn count_cpu_list(list: &str) -> Option<usize> {
    let mut n = 0;
    for part in list.split(',').filter(|p| !p.is_empty()) {
        n += match part.split_once('-') {
            Some((a, b)) => b.parse::<usize>().ok()?.checked_sub(a.parse::<usize>().ok()?)? + 1,
            None => part.parse::<usize>().map(|_| 1).ok()?,
        };
    }
    (n > 0).then_some(n)
}

/// The profile `auto` picks: an Android build takes `android-gpu` with LiteRT and `android-cpu` without it; a CUDA
/// build asked for `load.device` `cuda` takes `desktop-cuda`; anything else `desktop-cpu`. `auto` never moves a load
/// onto CUDA by itself: CUDA's output is not the CPU's, so it is picked only when the device is.
pub fn pick(facts: &Facts, device: Option<&str>) -> &'static Profile {
    let name = if facts.os == "android" {
        if facts.android_litert {
            "android-gpu"
        } else {
            "android-cpu"
        }
    } else if facts.cuda_built && device == Some("cuda") {
        "desktop-cuda"
    } else {
        "desktop-cpu"
    };
    profiles::profile(name).expect("every name pick returns is a profile")
}

/// The threads a profile asks for on `facts`.
pub fn threads(profile: &Profile, facts: &Facts) -> i32 {
    match profile.threads {
        Threads::Fixed(n) => n,
        Threads::PerformanceCores { cap } => {
            let cores = facts.performance_cores.unwrap_or(facts.physical_cores);
            let n = cores.min(facts.allowed_cpus).min(cap as usize).max(1);
            n as i32
        }
    }
}

/// What the step chose, for the timing report.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolution {
    /// The profile used.
    pub profile: &'static str,
    /// Whether `auto` picked it (`false`: it was named).
    pub auto: bool,
    /// The options it filled, each `(key, value)`: what was unset and is now the profile's.
    pub filled: Vec<(&'static str, String)>,
    /// What it was picked from.
    pub facts: Facts,
}

impl Resolution {
    /// The resolution as the timing report records it.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.profile,
            "picked_by": if self.auto { "auto" } else { "named" },
            "filled": self.filled.iter().map(|(k, v)| (k.to_string(), serde_json::Value::from(v.clone())))
                .collect::<serde_json::Map<_, _>>(),
            "facts": self.facts.to_json(),
        })
    }
}

/// Resolve `load.profile` on this platform and apply it to `load` ([`apply_with`] on [`Facts::read`]).
pub fn apply(load: &mut Load) -> Result<Resolution, String> {
    apply_with(load, Facts::read())
}

/// The refusal of a profile named for an engine the profiles are not measured on.
pub const NOT_QWEN: &str = "load.profile: the device profiles are measured on Qwen3-TTS; this engine keeps its own \
                            defaults (leave load.profile unset or auto)";

/// The step as a load runs it for `engine`: [`apply`] for Qwen3-TTS and the fake engine; `None` for another engine,
/// whose thread count was never measured under a profile, so it keeps its defaults, and a profile named for it is
/// refused ([`NOT_QWEN`]).
pub fn apply_for(engine: &str, load: &mut Load) -> Result<Option<Resolution>, String> {
    if matches!(engine, "qwen3-tts" | "fake") {
        return apply(load).map(Some);
    }
    match load.profile.as_deref() {
        None | Some("auto") => Ok(None),
        Some(_) => Err(NOT_QWEN.into()),
    }
}

/// Resolve `load.profile` on `facts`: `auto` (or unset) becomes the profile [`pick`] gives, and `load.profile` names
/// it afterwards. Then each setting the profile has and `load` leaves unset is filled: `load.threads`, and
/// `load.device`. A name that is not a profile is refused, naming the option.
pub fn apply_with(load: &mut Load, facts: Facts) -> Result<Resolution, String> {
    let named = load.profile.clone().filter(|n| n != "auto");
    let profile = match named.as_deref() {
        Some(n) => profiles::profile(n).ok_or_else(|| {
            format!(
                "load.profile: {n:?} is not a profile: expected one of {}",
                profiles::PROFILE_NAMES.join(", ")
            )
        })?,
        None => pick(&facts, load.device.as_deref()),
    };
    let mut filled = Vec::new();
    if load.threads.is_none() {
        let n = threads(profile, &facts);
        load.threads = Some(n);
        filled.push(("load.threads", n.to_string()));
    }
    if let (None, Some(device)) = (&load.device, profile.device) {
        load.device = Some(device.to_string());
        filled.push(("load.device", device.to_string()));
    }
    load.profile = Some(profile.name.to_string());
    let resolution = Resolution {
        profile: profile.name,
        auto: named.is_none(),
        filled,
        facts,
    };
    #[cfg(feature = "plant")]
    plant::resolved(&resolution);
    Ok(resolution)
}

/// Test-only (#830): plant the platform facts, for the calling thread or, through [`plant::ENV`], for a process (a
/// `ggtts-render` child), and record each resolution the step makes.
#[cfg(feature = "plant")]
#[doc(hidden)]
pub mod plant {
    use super::{Facts, Resolution};
    use std::cell::RefCell;

    /// In a process's environment, plants its facts: `android-litert`, `android`, `cuda` or `desktop:<cores>` (a
    /// desktop with that many performance cores, all allowed).
    pub const ENV: &str = "GGTTS_PLANT_PLATFORM";

    thread_local! {
        static FACTS: RefCell<Option<Facts>> = const { RefCell::new(None) };
        static RESOLVED: RefCell<Vec<(String, Option<i32>)>> = const { RefCell::new(Vec::new()) };
    }

    /// The facts a planted platform name stands for.
    pub fn platform(name: &str) -> Option<Facts> {
        let desktop = |cores: usize, cuda: bool| Facts {
            os: "linux",
            android_litert: false,
            cuda_built: cuda,
            performance_cores: Some(cores),
            physical_cores: cores,
            allowed_cpus: cores * 2,
        };
        Some(match name {
            "android-litert" | "android" => Facts {
                os: "android",
                android_litert: name == "android-litert",
                cuda_built: false,
                performance_cores: None,
                physical_cores: 8,
                allowed_cpus: 8,
            },
            "cuda" => desktop(8, true),
            _ => desktop(name.strip_prefix("desktop:")?.parse().ok()?, false),
        })
    }

    /// Plant `facts` for loads on this thread (`None` stops).
    pub fn plant(facts: Option<Facts>) {
        FACTS.with(|f| *f.borrow_mut() = facts);
    }

    pub(crate) fn facts() -> Option<Facts> {
        FACTS
            .with(|f| f.borrow().clone())
            .or_else(|| platform(&std::env::var(ENV).ok()?))
    }

    pub(crate) fn resolved(r: &Resolution) {
        RESOLVED.with(|v| {
            let threads = r
                .filled
                .iter()
                .find(|(k, _)| *k == "load.threads")
                .and_then(|(_, n)| n.parse().ok());
            v.borrow_mut().push((r.profile.to_string(), threads));
        })
    }

    /// The resolutions on this thread since the last call: each profile, and the threads it filled.
    pub fn taken() -> Vec<(String, Option<i32>)> {
        RESOLVED.with(|v| std::mem::take(&mut *v.borrow_mut()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn desktop(p: Option<usize>, physical: usize, allowed: usize) -> Facts {
        Facts {
            os: "windows",
            android_litert: false,
            cuda_built: false,
            performance_cores: p,
            physical_cores: physical,
            allowed_cpus: allowed,
        }
    }

    fn android(litert: bool) -> Facts {
        Facts {
            os: "android",
            android_litert: litert,
            cuda_built: false,
            performance_cores: None,
            physical_cores: 8,
            allowed_cpus: 8,
        }
    }

    fn cuda() -> Facts {
        Facts {
            cuda_built: true,
            ..desktop(None, 16, 24)
        }
    }

    fn resolve(load: &mut Load, facts: Facts) -> Resolution {
        apply_with(load, facts).unwrap()
    }

    /// #830 AC1: the names the option table lists are the profiles' (with `auto`).
    #[test]
    fn the_option_lists_the_profiles() {
        assert_eq!(ggtts_core::options::PROFILES, profiles::PROFILE_NAMES);
    }

    /// #830 AC2: `auto` picks each profile from its platform, and names it in `load.profile` afterwards.
    #[test]
    fn auto_picks_each_profile_from_its_platform() {
        let cases: [(Facts, Option<&str>, &str); 6] = [
            (android(true), None, "android-gpu"),
            (android(false), None, "android-cpu"),
            (cuda(), Some("cuda"), "desktop-cuda"),
            (cuda(), None, "desktop-cpu"),
            (cuda(), Some("cpu"), "desktop-cpu"),
            (desktop(Some(8), 16, 24), Some("cuda"), "desktop-cpu"),
        ];
        for (facts, device, want) in cases {
            for given in [None, Some("auto")] {
                let mut load = Load {
                    device: device.map(str::to_string),
                    profile: given.map(str::to_string),
                    ..Default::default()
                };
                let r = resolve(&mut load, facts.clone());
                assert_eq!((r.profile, r.auto), (want, true), "{facts:?} {device:?}");
                assert_eq!(load.profile.as_deref(), Some(want));
            }
        }
    }

    /// #829 / #830: unset threads are 4 on Android and with CUDA; on a desktop CPU the performance cores, at most 8,
    /// never more than the CPUs allowed, and the physical cores where the platform does not say which are which.
    #[test]
    fn unset_threads_are_the_profiles() {
        let cases: [(Facts, i32); 9] = [
            (android(true), 4),
            (android(false), 4),
            (desktop(Some(8), 16, 24), 8), // i9-12900K on Linux: 8 P + 8 E
            (desktop(None, 16, 24), 8),    // the same part where the OS does not say: 16 physical, capped
            (desktop(Some(6), 14, 20), 6), // 6 P + 8 E
            (desktop(None, 6, 12), 6),     // 6 cores, no efficiency cores
            (desktop(None, 4, 8), 4),
            (desktop(None, 16, 2), 2), // a process allowed two CPUs
            (desktop(None, 32, 64), 8),
        ];
        for (facts, want) in cases {
            let mut load = Load::default();
            resolve(&mut load, facts.clone());
            assert_eq!(load.threads, Some(want), "{facts:?}");
        }
        let mut load = Load {
            device: Some("cuda".into()),
            ..Default::default()
        };
        resolve(&mut load, cuda());
        assert_eq!((load.profile.as_deref(), load.threads), (Some("desktop-cuda"), Some(4)));
    }

    /// #830 AC3: every option a profile sets, given explicitly, wins over the profile, for every profile.
    #[test]
    fn explicit_options_win_over_every_profile() {
        for p in profiles::PROFILES {
            for facts in [android(true), android(false), cuda(), desktop(Some(8), 16, 24)] {
                let mut load = Load {
                    profile: Some(p.name.to_string()),
                    threads: Some(3),
                    device: Some("cpu".into()),
                    ..Default::default()
                };
                let r = resolve(&mut load, facts);
                assert_eq!(
                    (load.threads, load.device.as_deref()),
                    (Some(3), Some("cpu")),
                    "{}",
                    p.name
                );
                assert!(r.filled.is_empty(), "{}: {:?}", p.name, r.filled);
                assert_eq!((r.profile, r.auto), (p.name, false));
            }
        }
        // And every setting a profile has is one this test gives: a new one must be added above.
        for p in profiles::PROFILES {
            let mut load = Load {
                profile: Some(p.name.to_string()),
                ..Default::default()
            };
            let filled: Vec<&str> = resolve(&mut load, cuda()).filled.iter().map(|(k, _)| *k).collect();
            assert!(
                filled.iter().all(|k| ["load.threads", "load.device"].contains(k)),
                "{}: {filled:?}",
                p.name
            );
        }
    }

    /// A named profile is used as named, on any platform, and fills what it sets.
    #[test]
    fn a_named_profile_is_used_as_named() {
        let mut load = Load {
            profile: Some("desktop-cuda".into()),
            ..Default::default()
        };
        let r = resolve(&mut load, desktop(Some(8), 16, 24));
        assert_eq!((r.profile, r.auto), ("desktop-cuda", false));
        assert_eq!((load.device.as_deref(), load.threads), (Some("cuda"), Some(4)));
        let mut load = Load {
            profile: Some("android-cpu".into()),
            ..Default::default()
        };
        resolve(&mut load, desktop(Some(8), 16, 24));
        assert_eq!(load.threads, Some(4));
    }

    #[test]
    fn an_unknown_profile_is_refused_by_name() {
        let mut load = Load {
            profile: Some("phone".into()),
            ..Default::default()
        };
        let e = apply_with(&mut load, android(true)).unwrap_err();
        assert!(e.starts_with("load.profile: \"phone\" is not a profile"), "{e}");
        assert_eq!(load.threads, None, "a refused profile fills nothing");
    }

    #[test]
    fn the_timing_report_records_the_profile_and_its_facts() {
        let mut load = Load::default();
        let j = resolve(&mut load, desktop(Some(8), 16, 24)).to_json();
        assert_eq!(j["name"], "desktop-cpu");
        assert_eq!(j["picked_by"], "auto");
        assert_eq!(j["filled"]["load.threads"], "8");
        assert_eq!(j["facts"]["performance_cores"], 8);
        assert_eq!(j["facts"]["physical_cores"], 16);
    }

    #[test]
    fn cpu_lists_count() {
        assert_eq!(count_cpu_list("0-15"), Some(16));
        assert_eq!(count_cpu_list("0-3,8,10-11"), Some(7));
        assert_eq!(count_cpu_list(""), None);
        assert_eq!(count_cpu_list("x"), None);
        assert_eq!(count_cpu_list("5-2"), None);
    }

    /// This machine's facts read without failing, and give a positive count.
    #[test]
    fn this_platform_reads() {
        let f = Facts::read();
        assert!(f.physical_cores >= 1 && f.allowed_cpus >= 1);
        assert!(threads(profiles::profile("desktop-cpu").unwrap(), &f) >= 1);
    }
}
