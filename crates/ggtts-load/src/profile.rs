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

/// The performance cores, read from the OS, or `None` where it does not say which cores are which (a part with one
/// kind of core, or a platform with no source): then the caller counts physical cores. A performance core is any core
/// outside the slowest class, so a part with two kinds (Intel's P and E cores) counts its P cores, and one with three
/// (an Arm phone's little, big and prime) counts big and prime. Each core counts once, whatever its threads: E-cores
/// have no SMT, so halving a logical count (what this read before) is wrong on every hybrid Intel part.
///
/// * Windows: `GetSystemCpuSetInformation`, each CPU set's `EfficiencyClass` and core.
/// * Linux: the `cpu_core` PMU's CPU list on a hybrid Intel part, else each CPU's cpufreq maximum as its class; a CPU's
///   core is its package and `core_id`.
/// * macOS: `hw.perflevel0.physicalcpu`, when there is more than one performance level.
fn performance_cores() -> Option<usize> {
    #[cfg(windows)]
    return windows::classes().and_then(|c| performance_cores_of(&c));
    #[cfg(any(target_os = "linux", target_os = "android"))]
    return linux::classes().and_then(|c| performance_cores_of(&c));
    #[cfg(target_os = "macos")]
    return macos::performance_cores();
    #[allow(unreachable_code)]
    None
}

/// The performance cores among `cpus`, each `(core, class)` for one logical CPU: the distinct cores whose class is not
/// the lowest. `None` when there is only one class.
fn performance_cores_of(cpus: &[(u64, u64)]) -> Option<usize> {
    let lowest = cpus.iter().map(|(_, c)| *c).min()?;
    if cpus.iter().all(|(_, c)| *c == lowest) {
        return None;
    }
    let mut cores: Vec<u64> = cpus.iter().filter(|(_, c)| *c != lowest).map(|(k, _)| *k).collect();
    cores.sort_unstable();
    cores.dedup();
    Some(cores.len())
}

/// The CPUs in a kernel CPU list (`0-15,20,22-23`); `None` when it does not parse or is empty.
#[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]
fn cpu_list(list: &str) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    for part in list.split(',').filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b) = (a.parse::<usize>().ok()?, b.parse::<usize>().ok()?);
                if b < a {
                    return None;
                }
                out.extend(a..=b);
            }
            None => out.push(part.parse().ok()?),
        }
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod linux {
    /// The device's `/sys`. Frequency classes only on Arm, where big and little cores differ in their maximum: on
    /// x86 the maxima differ within one kind of core (Turbo Boost Max 3.0, AMD's preferred cores).
    pub(super) fn classes() -> Option<Vec<(u64, u64)>> {
        super::sysfs_classes(
            std::path::Path::new("/sys"),
            cfg!(any(target_arch = "aarch64", target_arch = "arm")),
        )
    }
}

/// Each online CPU's `(core, class)` under a sysfs `root`: its core is its package and `core_id`; its class is 1 when
/// the `cpu_core` PMU lists it (hybrid Intel), else, with `freq_classes`, its cpufreq maximum. `None` when neither
/// says which cores are which, and the caller counts physical cores.
#[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]
fn sysfs_classes(root: &std::path::Path, freq_classes: bool) -> Option<Vec<(u64, u64)>> {
    let read = |p: &str| std::fs::read_to_string(root.join(p)).ok().map(|s| s.trim().to_string());
    let online = cpu_list(&read("devices/system/cpu/online")?)?;
    let p_list = read("devices/cpu_core/cpus").and_then(|l| cpu_list(&l));
    if p_list.is_none() && !freq_classes {
        return None;
    }
    let mut out = Vec::new();
    for cpu in online {
        let topo = |f: &str| {
            read(&format!("devices/system/cpu/cpu{cpu}/topology/{f}"))?
                .parse::<u64>()
                .ok()
        };
        let core = (topo("physical_package_id").unwrap_or(0) << 32) | topo("core_id")?;
        let class = match &p_list {
            Some(p) => u64::from(p.contains(&cpu)),
            None => read(&format!("devices/system/cpu/cpu{cpu}/cpufreq/cpuinfo_max_freq"))?
                .parse()
                .ok()?,
        };
        out.push((core, class));
    }
    Some(out)
}

#[cfg(windows)]
mod windows {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetSystemCpuSetInformation(
            information: *mut u8,
            buffer_length: u32,
            returned_length: *mut u32,
            process: *mut std::ffi::c_void,
            flags: u32,
        ) -> i32;
    }

    /// Each CPU set's `(core, class)` from `GetSystemCpuSetInformation`.
    pub(super) fn classes() -> Option<Vec<(u64, u64)>> {
        let mut len = 0u32;
        // SAFETY: a null buffer of length 0 asks for the length only.
        unsafe { GetSystemCpuSetInformation(std::ptr::null_mut(), 0, &mut len, std::ptr::null_mut(), 0) };
        if len == 0 {
            return None;
        }
        // u64s, so the records (which hold a u64) are aligned.
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        let mut got = 0u32;
        // SAFETY: `buf` holds at least `len` bytes, and `got` is writable.
        let ok = unsafe { GetSystemCpuSetInformation(buf.as_mut_ptr().cast(), len, &mut got, std::ptr::null_mut(), 0) };
        if ok == 0 {
            return None;
        }
        // SAFETY: the call wrote `got` bytes into `buf`, which holds at least that many.
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), got.min(len) as usize) };
        super::parse_cpu_sets(bytes)
    }
}

/// `SYSTEM_CPU_SET_INFORMATION` records, each `(core, class)`: `Size` (u32) at 0, `Type` (u32, 0 is a CPU set) at 4,
/// then `Id` (u32) at 8, `Group` (u16) at 12, `LogicalProcessorIndex` at 14, `CoreIndex` at 15 and `EfficiencyClass`
/// at 18 (u8 each). A core is its group and core index.
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_cpu_sets(bytes: &[u8]) -> Option<Vec<(u64, u64)>> {
    let mut out = Vec::new();
    let mut at = 0usize;
    while at + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[at..at + 4].try_into().ok()?) as usize;
        let kind = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?);
        if size < 19 || at + size > bytes.len() {
            return None;
        }
        if kind == 0 {
            let group = u16::from_le_bytes(bytes[at + 12..at + 14].try_into().ok()?) as u64;
            let core = bytes[at + 15] as u64;
            out.push(((group << 8) | core, bytes[at + 18] as u64));
        }
        at += size;
    }
    (!out.is_empty()).then_some(out)
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{c_char, c_int, c_void};

    extern "C" {
        fn sysctlbyname(
            name: *const c_char,
            oldp: *mut c_void,
            oldlenp: *mut usize,
            newp: *mut c_void,
            newlen: usize,
        ) -> c_int;
    }

    fn read(name: &std::ffi::CStr) -> Option<u32> {
        let mut v = 0u32;
        let mut len = std::mem::size_of::<u32>();
        // SAFETY: `v` and `len` are writable and `len` is `v`'s size.
        let r = unsafe {
            sysctlbyname(
                name.as_ptr(),
                (&mut v as *mut u32).cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        (r == 0).then_some(v)
    }

    /// `hw.perflevel0.physicalcpu` on a part with more than one performance level (Apple silicon).
    pub(super) fn performance_cores() -> Option<usize> {
        if read(c"hw.nperflevels")? < 2 {
            return None;
        }
        read(c"hw.perflevel0.physicalcpu")
            .map(|n| n as usize)
            .filter(|n| *n > 0)
    }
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

/// The options a profile may fill when `auto` picks it (#830 AC6): only those whose output is byte-identical, or
/// known not to change quality. `load.device` is not one: CUDA's output is not the CPU's, so a profile with a device
/// is picked by `auto` only when that device was already given, and fills nothing there.
pub const SPEED_ONLY: &[&str] = &[
    "load.threads",
    "load.decoder_threads",
    "render.scheduler",
    "load.codec_runtime",
];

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

    /// #830 AC6: on every platform and every given device, what `auto` (and a saved `auto` choice) fills is speed
    /// only. A profile that set `load.device` for a platform `auto` picks it on fails here.
    #[test]
    fn auto_fills_speed_only_settings() {
        let platforms = [
            android(true),
            android(false),
            cuda(),
            desktop(Some(8), 16, 24),
            desktop(None, 4, 8),
        ];
        for facts in platforms {
            for device in [None, Some("cpu"), Some("cuda")] {
                let mut load = Load {
                    device: device.map(str::to_string),
                    ..Default::default()
                };
                let r = resolve(&mut load, facts.clone());
                for (k, v) in &r.filled {
                    assert!(
                        SPEED_ONLY.contains(k),
                        "{} on {facts:?} {device:?} fills {k}={v}",
                        r.profile
                    );
                }
                assert_eq!(
                    load.device.as_deref(),
                    device,
                    "{}: auto never changes the device",
                    r.profile
                );
            }
        }
        // And only a profile auto picks on a given device names one.
        for p in profiles::PROFILES {
            assert!(
                p.device.is_none() || p.name == "desktop-cuda",
                "{} names a device",
                p.name
            );
        }
    }

    #[test]
    fn cpu_lists_parse() {
        assert_eq!(cpu_list("0-3,8,10-11"), Some(vec![0, 1, 2, 3, 8, 10, 11]));
        assert_eq!(cpu_list("0-15").map(|v| v.len()), Some(16));
        assert_eq!(cpu_list(""), None);
        assert_eq!(cpu_list("x"), None);
        assert_eq!(cpu_list("5-2"), None);
    }

    /// Logical CPUs `(core, class)` for a part with `p` SMT performance cores (two threads each) and `e` single-thread
    /// efficiency cores, as Linux and Windows both describe it.
    fn hybrid(p: u64, e: u64) -> Vec<(u64, u64)> {
        let mut v = Vec::new();
        for core in 0..p {
            v.push((core, 1));
            v.push((core, 1));
        }
        for core in p..p + e {
            v.push((core, 0));
        }
        v
    }

    /// The count itself, on each hybrid part the review named: E-cores have no SMT, so halving a logical count over
    /// or under-counts; distinct cores outside the slowest class are right on all of them.
    #[test]
    fn performance_cores_are_the_cores_outside_the_slowest_class() {
        assert_eq!(performance_cores_of(&hybrid(8, 8)), Some(8)); // i9-12900K: 24 logical, 16 physical
        assert_eq!(performance_cores_of(&hybrid(6, 4)), Some(6)); // 6P + 4E: 16 logical, 10 physical
        assert_eq!(performance_cores_of(&hybrid(6, 8)), Some(6)); // 6P + 8E: 20 logical, 14 physical
        assert_eq!(performance_cores_of(&hybrid(2, 8)), Some(2)); // a laptop part: 2P + 8E
                                                                  // One kind of core: the platform does not say, so the caller counts physical cores.
        assert_eq!(performance_cores_of(&hybrid(8, 0)), None);
        assert_eq!(performance_cores_of(&[]), None);
        // An Arm phone by cpufreq maximum: 4 little, 3 big, 1 prime; big and prime are the performance cores.
        let phone: Vec<(u64, u64)> = (0..8)
            .map(|c| {
                (
                    c,
                    if c < 4 {
                        1_800_000
                    } else if c < 7 {
                        2_800_000
                    } else {
                        3_200_000
                    },
                )
            })
            .collect();
        assert_eq!(performance_cores_of(&phone), Some(4));
    }

    /// `SYSTEM_CPU_SET_INFORMATION` records as Windows lays them out, read back as `(core, class)`.
    /// A planted sysfs tree: `cpus` is each online CPU's `(core_id, cpufreq max)`, `p_cores` the `cpu_core` list.
    fn sysfs(name: &str, cpus: &[(u64, u64)], p_cores: Option<&str>) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("ggtts-sysfs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cpu = root.join("devices/system/cpu");
        std::fs::create_dir_all(&cpu).unwrap();
        std::fs::write(cpu.join("online"), format!("0-{}\n", cpus.len() - 1)).unwrap();
        for (i, (core, freq)) in cpus.iter().enumerate() {
            let dir = cpu.join(format!("cpu{i}"));
            std::fs::create_dir_all(dir.join("topology")).unwrap();
            std::fs::create_dir_all(dir.join("cpufreq")).unwrap();
            std::fs::write(dir.join("topology/core_id"), format!("{core}\n")).unwrap();
            std::fs::write(dir.join("topology/physical_package_id"), "0\n").unwrap();
            std::fs::write(dir.join("cpufreq/cpuinfo_max_freq"), format!("{freq}\n")).unwrap();
        }
        if let Some(list) = p_cores {
            std::fs::create_dir_all(root.join("devices/cpu_core")).unwrap();
            std::fs::write(root.join("devices/cpu_core/cpus"), format!("{list}\n")).unwrap();
        }
        root
    }

    /// The Linux reader on planted trees: a hybrid Intel part by its `cpu_core` list, an Arm phone by its cpufreq
    /// classes, and an x86 part whose maxima differ within one kind of core (Turbo Boost Max 3.0) reads no classes,
    /// so it counts physical cores rather than the two fastest.
    #[test]
    fn the_linux_reader_reads_planted_sysfs_trees() {
        let pcores =
            |root: &std::path::Path, freq: bool| sysfs_classes(root, freq).and_then(|c| performance_cores_of(&c));
        // i9-12900K: 8 P cores with two threads each (CPUs 0-15), 8 E cores (16-23).
        let intel: Vec<(u64, u64)> = (0..16)
            .map(|i| (i / 2, 4_900_000))
            .chain((8..16).map(|c| (c, 3_900_000)))
            .collect();
        let root = sysfs("intel", &intel, Some("0-15"));
        assert_eq!((pcores(&root, false), pcores(&root, true)), (Some(8), Some(8)));
        // A phone: 4 little, 3 big and 1 prime core.
        let phone = [
            (0, 1_800_000),
            (1, 1_800_000),
            (2, 1_800_000),
            (3, 1_800_000),
            (4, 2_400_000),
            (5, 2_400_000),
            (6, 2_400_000),
            (7, 3_000_000),
        ];
        let arm = sysfs("arm", &phone, None);
        assert_eq!((pcores(&arm, true), pcores(&arm, false)), (Some(4), None));
        // A 10-core x86 part with two favoured cores: one kind of core, so no classes on x86.
        let favoured: Vec<(u64, u64)> = (0..10)
            .map(|c| (c, if c < 2 { 5_300_000 } else { 5_100_000 }))
            .collect();
        let x86 = sysfs("x86", &favoured, None);
        assert_eq!(pcores(&x86, false), None);
        for r in [root, arm, x86] {
            let _ = std::fs::remove_dir_all(r);
        }
    }

    #[test]
    fn windows_cpu_sets_parse() {
        fn record(group: u16, lp: u8, core: u8, class: u8) -> Vec<u8> {
            let mut r = vec![0u8; 32];
            r[0..4].copy_from_slice(&32u32.to_le_bytes());
            r[4..8].copy_from_slice(&0u32.to_le_bytes());
            r[8..12].copy_from_slice(&(256 + lp as u32).to_le_bytes());
            r[12..14].copy_from_slice(&group.to_le_bytes());
            r[14] = lp;
            r[15] = core;
            r[18] = class;
            r
        }
        // A 12900K's layout: P-core threads 0-15 on cores 0, 2, 4, ... (two per core, CoreIndex the first thread's),
        // E-cores 16-23 one thread each.
        let mut bytes = Vec::new();
        for lp in 0..16u8 {
            bytes.extend(record(0, lp, lp & !1, 1));
        }
        for lp in 16..24u8 {
            bytes.extend(record(0, lp, lp, 0));
        }
        let sets = parse_cpu_sets(&bytes).unwrap();
        assert_eq!(sets.len(), 24);
        assert_eq!(performance_cores_of(&sets), Some(8));
        // A record whose size runs past the buffer is refused, not read.
        assert_eq!(parse_cpu_sets(&bytes[..40]), None);
    }

    /// This machine's facts read without failing, and give a positive count.
    #[test]
    fn this_platform_reads() {
        let f = Facts::read();
        assert!(f.physical_cores >= 1 && f.allowed_cpus >= 1);
        assert!(threads(profiles::profile("desktop-cpu").unwrap(), &f) >= 1);
    }
}
