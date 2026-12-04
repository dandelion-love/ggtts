//! `load.profile` (#830): the one step that picks a device profile for `auto`, from the platform, and applies the
//! chosen profile's settings ([`ggtts_models::profiles`]) to what the caller left unset. Every front end runs it,
//! through [`crate::resolve`] or, for `ggtts-render`, its own model resolution, before anything is loaded. An option
//! given explicitly always wins: the profile fills only what is unset.

use ggtts_core::options::Load;
use ggtts_models::profiles::{self, Profile, Threads};
use std::path::{Path, PathBuf};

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

/// How the profile a load used was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickedBy {
    /// `auto`, from the platform: `load.profile` unset with nothing saved, or `auto` named.
    Auto,
    /// Named in `load.profile`.
    Named,
    /// `load.profile` unset, and the profile [`configure`] saved in the cache root used.
    Configured,
}

impl PickedBy {
    pub fn as_str(self) -> &'static str {
        match self {
            PickedBy::Auto => "auto",
            PickedBy::Named => "named",
            PickedBy::Configured => "configured",
        }
    }
}

/// What the step chose, for the timing report.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolution {
    /// The profile used.
    pub profile: &'static str,
    /// How it was chosen.
    pub picked_by: PickedBy,
    /// The options it filled, each `(key, value)`: what was unset and is now the profile's.
    pub filled: Vec<(&'static str, String)>,
    /// What it was picked from.
    pub facts: Facts,
    /// A saved profile that could not be used, and why: the load fell back to `auto`. `None` when nothing was saved,
    /// or the saved one was used.
    pub saved_ignored: Option<String>,
}

impl Resolution {
    /// The resolution as the timing report records it.
    pub fn to_json(&self) -> serde_json::Value {
        let mut j = serde_json::json!({
            "name": self.profile,
            "picked_by": self.picked_by.as_str(),
            "filled": self.filled.iter().map(|(k, v)| (k.to_string(), serde_json::Value::from(v.clone())))
                .collect::<serde_json::Map<_, _>>(),
            "facts": self.facts.to_json(),
        });
        if let Some(why) = &self.saved_ignored {
            j["saved_ignored"] = why.clone().into();
        }
        j
    }
}

/// Resolve `load.profile` on this platform and apply it to `load` ([`apply_saved`] on [`Facts::read`] and, when
/// `load.profile` is unset, the profile saved in `load.cache_dir`'s cache root by [`configure`]).
pub fn apply(load: &mut Load) -> Result<Resolution, String> {
    let facts = Facts::read();
    let saved = if load.profile.is_none() {
        read_saved(load.cache_dir.as_deref())
    } else {
        None
    };
    apply_saved(load, facts, saved)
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
    apply_saved(load, facts, None)
}

/// [`apply_with`], where `saved` is what [`read_saved`] found when `load.profile` was unset: a profile's name, used as
/// though named ([`PickedBy::Configured`]), or why the saved file cannot be used, in which case `auto` picks and the
/// reason is recorded. An explicit `load.profile`, `auto` included, ignores `saved`.
pub fn apply_saved(load: &mut Load, facts: Facts, saved: Option<Result<String, String>>) -> Result<Resolution, String> {
    let given = load.profile.clone();
    let (saved_name, saved_ignored) = match (&given, saved) {
        (None, Some(Ok(n))) => match profiles::profile(&n) {
            Some(_) => (Some(n), None),
            None => (
                None,
                Some(format!("the saved profile {n:?} is not a profile in this build")),
            ),
        },
        (None, Some(Err(why))) => (None, Some(why)),
        _ => (None, None),
    };
    let named = given.filter(|n| n != "auto");
    let (profile, picked_by) = match (named.as_deref(), saved_name.as_deref()) {
        (Some(n), _) => (
            profiles::profile(n).ok_or_else(|| {
                format!(
                    "load.profile: {n:?} is not a profile: expected one of {}",
                    profiles::PROFILE_NAMES.join(", ")
                )
            })?,
            PickedBy::Named,
        ),
        (None, Some(n)) => (profiles::profile(n).expect("checked above"), PickedBy::Configured),
        (None, None) => (pick(&facts, load.device.as_deref()), PickedBy::Auto),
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
        picked_by,
        filled,
        facts,
        saved_ignored,
    };
    #[cfg(feature = "plant")]
    plant::resolved(&resolution);
    Ok(resolution)
}

// ── configure: a person sets their install up once ───────────────────────────────────────────────────────────────

/// The file [`configure`] writes in the cache root, and that a load reads when `load.profile` is unset.
pub const SAVED_FILE: &str = "profile.json";
/// Its `format`.
pub const SAVED_FORMAT: &str = "ggtts-profile/1";

/// Where the saved profile lives for a load with `cache_dir` (`load.cache_dir`; `None`, the per-user cache).
pub fn saved_path(cache_dir: Option<&Path>) -> Result<PathBuf, String> {
    crate::cache_root(cache_dir).map(|r| r.join(SAVED_FILE))
}

/// The profile [`configure`] saved for `cache_dir`: `None` when there is none; its name; or why the file cannot be
/// used (unreadable, not JSON, another format, no profile name). A load never fails on it: it falls back to `auto`
/// and records the reason.
pub fn read_saved(cache_dir: Option<&Path>) -> Option<Result<String, String>> {
    #[cfg(feature = "plant")]
    if let Some(planted) = plant::saved() {
        return planted;
    }
    let path = saved_path(cache_dir).ok()?;
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => return Some(Err(format!("{}: {e}", path.display()))),
    };
    Some(parse_saved(&text).map_err(|e| format!("{}: {e}", path.display())))
}

fn parse_saved(text: &str) -> Result<String, String> {
    let v: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
    if v["format"] != SAVED_FORMAT {
        return Err(format!("format is {}, not {SAVED_FORMAT}", v["format"]));
    }
    v["profile"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "it names no profile".to_string())
}

/// What a person asks [`configure`] for. Unset fields are `auto`, the build's device, online, and the per-user cache.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Configure {
    /// The engine; only Qwen3-TTS (and the fake engine) has profiles. `None` is Qwen3-TTS.
    pub engine: Option<String>,
    /// A profile's name, or `auto` (`None`): pick from the platform.
    pub profile: Option<String>,
    /// `load.device`: `cuda` lets `auto` pick `desktop-cuda` in a CUDA build.
    pub device: Option<String>,
    /// Never download: a missing file is reported, not fetched.
    pub offline: bool,
    /// `load.cache_dir`: where the files and the saved profile go.
    pub cache_dir: Option<PathBuf>,
}

/// The options [`Configure`] takes from an options document or a command line; the log options are taken too, and
/// any other is refused ([`Configure::from_options`]).
pub const CONFIGURE_KEYS: &[&str] = &[
    "load.engine",
    "load.profile",
    "load.device",
    "load.offline",
    "load.cache_dir",
];

impl Configure {
    /// The request `o` makes, every front end's way in: an option given that is not one of [`CONFIGURE_KEYS`] or a log
    /// option is refused, as `(key, message)`.
    pub fn from_options(o: &ggtts_core::options::Options) -> Result<Self, (String, String)> {
        let log = ["observe.log_level", "observe.log_format"];
        let given = o
            .marks
            .sources
            .iter()
            .filter(|(_, s)| **s != ggtts_core::options::Source::Environment)
            .map(|(k, _)| k);
        if let Some(k) = given
            .into_iter()
            .find(|k| !CONFIGURE_KEYS.contains(&k.as_str()) && !log.contains(&k.as_str()))
        {
            return Err((
                k.clone(),
                format!(
                    "{k}: configure takes only {} and the log options",
                    CONFIGURE_KEYS.join(", ")
                ),
            ));
        }
        Ok(Self::of(&o.load))
    }

    /// The request an options document's load section makes: `load.engine`, `load.profile`, `load.device`,
    /// `load.offline` and `load.cache_dir`.
    pub fn of(load: &Load) -> Self {
        Configure {
            engine: Some(load.engine.clone()).filter(|e| !e.is_empty() && e != "auto"),
            profile: load.profile.clone(),
            device: load.device.clone(),
            offline: load.offline,
            cache_dir: load.cache_dir.clone(),
        }
    }
}

/// Set this install up for this device, once, at a person's request: pick the profile (`auto` from the platform, or
/// the one named), fetch the files it renders with that the cache lacks (never when `offline`), and save the choice
/// as [`SAVED_FILE`] in the cache root, so every later load with `load.profile` unset uses it. Returns the saved
/// record with `saved` (its path) added: the profile, how it was picked, the facts read, the settings it fills, and
/// each file with whether it is present, its size, and whether this call fetched it. Every front end runs this one
/// function.
pub fn configure(
    req: &Configure,
    fetch: &dyn ggtts_models::Fetch,
    say: &mut dyn FnMut(&str),
) -> Result<serde_json::Value, String> {
    configure_with(req, Facts::read(), fetch, say)
}

/// [`configure`] on `facts`.
pub fn configure_with(
    req: &Configure,
    facts: Facts,
    fetch: &dyn ggtts_models::Fetch,
    say: &mut dyn FnMut(&str),
) -> Result<serde_json::Value, String> {
    let engine = req.engine.as_deref().unwrap_or("qwen3-tts");
    if !matches!(engine, "qwen3-tts" | "fake") {
        return Err(NOT_QWEN.into());
    }
    let mut load = Load {
        profile: Some(req.profile.clone().unwrap_or_else(|| "auto".into())),
        device: req.device.clone(),
        ..Default::default()
    };
    let r = apply_with(&mut load, facts)?;
    let profile = profiles::profile(r.profile).expect("apply_with returns a profile");
    let root = crate::cache_root(req.cache_dir.as_deref())?;
    let cache = ggtts_models::Cache::new(root.clone());
    let files = fetch_files(&cache, profile.files, req.offline, fetch, say)?;
    let resolved = r.to_json();
    let mut record = serde_json::json!({
        "format": SAVED_FORMAT,
        "profile": r.profile,
        "picked_by": r.picked_by.as_str(),
        "settings": resolved["filled"],
        "facts": resolved["facts"],
        "files": files,
        "ggtts": env!("CARGO_PKG_VERSION"),
    });
    let path = root.join(SAVED_FILE);
    std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    let tmp = root.join(format!("{SAVED_FILE}.tmp-{}", std::process::id()));
    std::fs::write(&tmp, format!("{record:#}\n")).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", path.display())
    })?;
    record["saved"] = path.display().to_string().into();
    Ok(record)
}

/// Each of `files` in `cache`: present already, fetched now (unless `offline`), or missing.
fn fetch_files(
    cache: &ggtts_models::Cache,
    files: &[&ggtts_models::Pinned],
    offline: bool,
    fetch: &dyn ggtts_models::Fetch,
    say: &mut dyn FnMut(&str),
) -> Result<Vec<serde_json::Value>, String> {
    let mut out = Vec::new();
    for f in files {
        let mut present = cache.check(f, say)?;
        let mut fetched = false;
        if !present && !offline {
            say(&format!(
                "downloading {} ({})",
                f.file_name,
                ggtts_models::human(f.size)
            ));
            cache.download(f, fetch, say)?;
            present = true;
            fetched = true;
        }
        out.push(serde_json::json!({
            "role": f.role, "file": f.file_name, "size": f.size, "sha256": f.sha256,
            "present": present, "fetched": fetched, "path": cache.path_for(f).display().to_string(),
        }));
    }
    Ok(out)
}

/// The report [`configure`] returns, as lines for a person.
pub fn configure_lines(report: &serde_json::Value) -> Vec<String> {
    let settings: Vec<String> = report["settings"]
        .as_object()
        .map(|m| {
            m.iter()
                .map(|(k, v)| format!("{} {}", k.trim_start_matches("load."), v.as_str().unwrap_or("")))
                .collect()
        })
        .unwrap_or_default();
    let mut lines = vec![format!(
        "profile {} ({}): {}",
        report["profile"].as_str().unwrap_or("?"),
        report["picked_by"].as_str().unwrap_or("?"),
        if settings.is_empty() {
            "no settings".into()
        } else {
            settings.join(", ")
        }
    )];
    for f in report["files"].as_array().into_iter().flatten() {
        let state = match (f["present"].as_bool(), f["fetched"].as_bool()) {
            (Some(true), Some(true)) => "downloaded",
            (Some(true), _) => "present",
            _ => "missing (offline)",
        };
        lines.push(format!(
            "  {:<8} {} ({}) {state}",
            f["role"].as_str().unwrap_or(""),
            f["file"].as_str().unwrap_or(""),
            ggtts_models::human(f["size"].as_u64().unwrap_or(0)),
        ));
    }
    lines.push(format!("saved {}", report["saved"].as_str().unwrap_or("")));
    lines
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
        static SAVED: RefCell<Saved> = const { RefCell::new(Saved::Hidden) };
    }

    /// What [`super::read_saved`] finds on a thread with planted facts.
    #[derive(Debug, Clone)]
    pub enum Saved {
        /// Nothing (the default): planting facts on a thread hides the real saved file from it, so a machine's own
        /// setup never reaches a test.
        Hidden,
        /// This.
        Given(Option<Result<String, String>>),
        /// The real file, in the load's cache root: for a probe that configures, then loads.
        File,
    }

    /// Plant what [`super::read_saved`] finds on this thread while facts are planted here. Planting facts resets it
    /// to [`Saved::Hidden`].
    pub fn plant_saved(saved: Saved) {
        SAVED.with(|s| *s.borrow_mut() = saved);
    }

    /// `Some` while this thread has planted facts and does not read the file: what it planted as saved.
    pub(crate) fn saved() -> Option<Option<Result<String, String>>> {
        if FACTS.with(|f| f.borrow().is_none()) {
            return None;
        }
        match SAVED.with(|s| s.borrow().clone()) {
            Saved::Hidden => Some(None),
            Saved::Given(g) => Some(g),
            Saved::File => None,
        }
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
        SAVED.with(|s| *s.borrow_mut() = Saved::Hidden);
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
                assert_eq!((r.profile, r.picked_by), (want, PickedBy::Auto), "{facts:?} {device:?}");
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
                assert_eq!((r.profile, r.picked_by), (p.name, PickedBy::Named));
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
        assert_eq!((r.profile, r.picked_by), ("desktop-cuda", PickedBy::Named));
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

    // ── configure (#830 AC8) ──

    struct NoNetwork;
    impl ggtts_models::Fetch for NoNetwork {
        fn open(&self, url: &str) -> Result<Box<dyn std::io::Read>, String> {
            Err(format!("no network in this test: {url}"))
        }
    }

    struct Serve(Vec<u8>);
    impl ggtts_models::Fetch for Serve {
        fn open(&self, _url: &str) -> Result<Box<dyn std::io::Read>, String> {
            Ok(Box::new(std::io::Cursor::new(self.0.clone())))
        }
    }

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ggtts-profile-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A saved profile is used when `load.profile` is unset, recorded as `configured`; `auto` named or a profile named
    /// ignores it; and explicit options still win over it.
    #[test]
    fn a_saved_profile_is_used_when_unset_and_never_over_an_explicit_choice() {
        let saved = || Some(Ok("android-cpu".to_string()));
        let mut load = Load::default();
        let r = apply_saved(&mut load, desktop(Some(8), 16, 24), saved()).unwrap();
        assert_eq!(
            (r.profile, r.picked_by, load.threads),
            ("android-cpu", PickedBy::Configured, Some(4))
        );
        assert_eq!(r.to_json()["picked_by"], "configured");

        let mut load = Load {
            profile: Some("auto".into()),
            ..Default::default()
        };
        let r = apply_saved(&mut load, desktop(Some(8), 16, 24), saved()).unwrap();
        assert_eq!(
            (r.profile, r.picked_by, load.threads),
            ("desktop-cpu", PickedBy::Auto, Some(8))
        );

        let mut load = Load {
            profile: Some("desktop-cuda".into()),
            ..Default::default()
        };
        let r = apply_saved(&mut load, desktop(Some(8), 16, 24), saved()).unwrap();
        assert_eq!((r.profile, r.picked_by), ("desktop-cuda", PickedBy::Named));

        let mut load = Load {
            threads: Some(3),
            ..Default::default()
        };
        apply_saved(&mut load, desktop(Some(8), 16, 24), saved()).unwrap();
        assert_eq!(load.threads, Some(3));
    }

    /// A saved file that cannot be used never fails a load: `auto` picks, and the reason is in the report.
    #[test]
    fn an_unusable_saved_profile_falls_back_to_auto_and_says_why() {
        for saved in [Ok("phone".to_string()), Err("profile.json: not JSON".to_string())] {
            let mut load = Load::default();
            let r = apply_saved(&mut load, desktop(Some(8), 16, 24), Some(saved.clone())).unwrap();
            assert_eq!((r.profile, r.picked_by), ("desktop-cpu", PickedBy::Auto), "{saved:?}");
            assert!(
                r.to_json()["saved_ignored"].as_str().is_some_and(|w| !w.is_empty()),
                "{saved:?}"
            );
        }
        assert!(parse_saved("{}").is_err());
        assert!(parse_saved(r#"{"format":"ggtts-profile/1"}"#).is_err());
        assert_eq!(
            parse_saved(r#"{"format":"ggtts-profile/1","profile":"android-gpu"}"#).unwrap(),
            "android-gpu"
        );
    }

    /// `configure` picks for the platform, reports each file, saves the choice, and a later load in the same cache
    /// with `load.profile` unset reads it back as `configured`.
    #[test]
    fn configure_saves_the_profile_a_later_load_uses() {
        let dir = scratch("save");
        for (facts, device, want) in [
            (android(true), None, "android-gpu"),
            (android(false), None, "android-cpu"),
            (cuda(), Some("cuda"), "desktop-cuda"),
            (desktop(Some(6), 14, 20), None, "desktop-cpu"),
        ] {
            let req = Configure {
                device: device.map(str::to_string),
                offline: true,
                cache_dir: Some(dir.clone()),
                ..Default::default()
            };
            let report = configure_with(&req, facts, &NoNetwork, &mut |_| {}).unwrap();
            assert_eq!(
                (report["profile"].as_str(), report["picked_by"].as_str()),
                (Some(want), Some("auto"))
            );
            let files = report["files"].as_array().unwrap();
            assert_eq!(files.len(), profiles::profile(want).unwrap().files.len(), "{want}");
            assert!(
                files.iter().all(|f| f["present"] == false && f["fetched"] == false),
                "{want}: {files:?}"
            );
            assert_eq!(read_saved(Some(&dir)), Some(Ok(want.to_string())));
            let lines = configure_lines(&report).join("\n");
            assert!(
                lines.starts_with(&format!("profile {want} (auto)")) && lines.contains("missing (offline)"),
                "{lines}"
            );
        }
        // Named.
        let req = Configure {
            profile: Some("android-cpu".into()),
            offline: true,
            cache_dir: Some(dir.clone()),
            ..Default::default()
        };
        let report = configure_with(&req, desktop(Some(8), 16, 24), &NoNetwork, &mut |_| {}).unwrap();
        assert_eq!(
            (report["profile"].as_str(), report["picked_by"].as_str()),
            (Some("android-cpu"), Some("named"))
        );
        let mut load = Load {
            cache_dir: Some(dir.clone()),
            ..Default::default()
        };
        let saved = read_saved(load.cache_dir.as_deref());
        let r = apply_saved(&mut load, desktop(Some(8), 16, 24), saved).unwrap();
        assert_eq!((r.profile, r.picked_by), ("android-cpu", PickedBy::Configured));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn configure_refuses_another_engine_and_an_unknown_profile() {
        let dir = scratch("refuse");
        let req = Configure {
            engine: Some("kitten-tts-2".into()),
            cache_dir: Some(dir.clone()),
            ..Default::default()
        };
        assert_eq!(
            configure_with(&req, android(true), &NoNetwork, &mut |_| {}).unwrap_err(),
            NOT_QWEN
        );
        let req = Configure {
            profile: Some("phone".into()),
            cache_dir: Some(dir.clone()),
            ..Default::default()
        };
        assert!(configure_with(&req, android(true), &NoNetwork, &mut |_| {}).is_err());
        assert_eq!(read_saved(Some(&dir)), None, "a refused configure saves nothing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A missing file is fetched into the cache and verified against its pin; a present one is not fetched again;
    /// offline, a missing one is reported and nothing is fetched.
    #[test]
    fn configure_fetches_what_is_missing_and_only_that() {
        let dir = scratch("fetch");
        let bytes = b"a profile's file".to_vec();
        std::fs::write(dir.join("src"), &bytes).unwrap();
        let sha: &'static str = Box::leak(ggtts_models::sha256_file(&dir.join("src")).unwrap().into_boxed_str());
        let pinned: &'static ggtts_models::Pinned = Box::leak(Box::new(ggtts_models::Pinned {
            role: "codec_litert",
            file_name: "f.bin",
            url: "https://example.invalid/f.bin",
            size: bytes.len() as u64,
            sha256: sha,
            licence: "test",
        }));
        let cache = ggtts_models::Cache::new(dir.join("cache"));
        let offline = fetch_files(&cache, &[pinned], true, &NoNetwork, &mut |_| {}).unwrap();
        assert_eq!(
            (offline[0]["present"].as_bool(), offline[0]["fetched"].as_bool()),
            (Some(false), Some(false))
        );
        let got = fetch_files(&cache, &[pinned], false, &Serve(bytes.clone()), &mut |_| {}).unwrap();
        assert_eq!(
            (got[0]["present"].as_bool(), got[0]["fetched"].as_bool()),
            (Some(true), Some(true))
        );
        assert_eq!(std::fs::read(cache.path_for(pinned)).unwrap(), bytes);
        let again = fetch_files(&cache, &[pinned], false, &NoNetwork, &mut |_| {}).unwrap();
        assert_eq!(
            (again[0]["present"].as_bool(), again[0]["fetched"].as_bool()),
            (Some(true), Some(false))
        );
        // A download that does not match its pin is refused, and nothing is left in place.
        let bad = ggtts_models::Cache::new(dir.join("bad"));
        assert!(fetch_files(&bad, &[pinned], false, &Serve(b"other".to_vec()), &mut |_| {}).is_err());
        assert!(!bad.path_for(pinned).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
