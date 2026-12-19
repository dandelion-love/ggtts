//! An engine's model files by role, and its device profiles: the loader resolves what a load gives against the
//! roles of the engine's registry row, and runs a device profile only for an engine that has one. No model file is
//! read: the latent test engine names the roles of an engine of latents and opens without them.

use std::io::Read;
use std::path::PathBuf;

use ggtts_core::engines;
use ggtts_load::{load, profile, resolve, Request, Tuning};
use ggtts_models::Fetch;

/// A fetcher that must never be called.
struct NoNetwork;

impl Fetch for NoNetwork {
    fn open(&self, url: &str) -> Result<Box<dyn Read>, String> {
        panic!("tried to download {url}")
    }
}

fn resolved(req: &mut Request) -> Result<Vec<(String, PathBuf)>, String> {
    resolve(req, &|| panic!("no cache is needed"), &NoNetwork, &mut |_| {})
        .map(|files| files.into_iter().map(|f| (f.role, f.path)).collect())
}

fn latent(file: &[&str]) -> Request {
    Request {
        engine: "fake-latent".into(),
        model: Some("lm.gguf".into()),
        codec: Some("vae.gguf".into()),
        file: file.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    }
}

/// Every file of every released model has a role of its engine's registry row, so a release resolves by role.
#[test]
fn every_released_file_has_a_role_of_its_engine() {
    for release in ggtts_models::RELEASES {
        let row = engines::row(release.engine).expect("a release names a registered engine");
        for f in release.files {
            assert!(
                row.role(f.role).is_some(),
                "{}: {} has no role {:?}",
                release.name,
                row.name,
                f.role
            );
        }
        // The files a release must have are roles a positional load gives, in the row's order.
        let options: Vec<&str> = release.files.iter().map(|f| row.role(f.role).unwrap().option).collect();
        // An engine whose model is one file has no codec to release.
        assert!(
            options == ["model", "codec"] || options == ["model"],
            "{}",
            release.name
        );
    }
    let litert = &ggtts_models::QWEN3_TTS_CODEC_LITERT;
    let role = engines::row("qwen3-tts")
        .unwrap()
        .role(litert.role)
        .expect("the LiteRT export has a role");
    assert_eq!((role.option, role.required), ("codec_litert", false));
}

/// The two positional files take the engine's first two roles, and a third role is given by key.
#[test]
fn given_paths_resolve_against_the_engines_roles() {
    let mut req = latent(&[]);
    assert_eq!(
        resolved(&mut req).unwrap(),
        [
            ("model".to_string(), PathBuf::from("lm.gguf")),
            ("vae".to_string(), PathBuf::from("vae.gguf"))
        ]
    );
    let mut req = latent(&["vae_encoder=enc.gguf"]);
    let files = resolved(&mut req).unwrap();
    let roles: Vec<&str> = files.iter().map(|(r, _)| r.as_str()).collect();
    assert_eq!(roles, ["model", "vae", "vae_encoder"]);
    assert_eq!(files[2].1, PathBuf::from("enc.gguf"));
    // A path that holds an equals sign is split at the first one only.
    let mut req = latent(&["vae_encoder=dir/a=b.gguf"]);
    assert_eq!(resolved(&mut req).unwrap()[2].1, PathBuf::from("dir/a=b.gguf"));
    // The engine opens: it reads none of them.
    assert_eq!(load(&req).unwrap().info().family, "fake-latent");
    // Every role is optional on it, so it also loads with none.
    let mut bare = Request {
        engine: "fake-latent".into(),
        ..Default::default()
    };
    assert!(resolved(&mut bare).unwrap().is_empty());

    // Qwen3-TTS: the same three options, under its own role names; the LiteRT export keeps its option.
    let row = engines::row("qwen3-tts").unwrap();
    let qwen = Request {
        engine: "qwen3-tts".into(),
        model: Some("t.gguf".into()),
        codec: Some("c.gguf".into()),
        voice: Some("v.json".into()),
        codec_litert: Some("c.tflite".into()),
        ..Default::default()
    };
    let roles: Vec<String> = qwen.files_given(row).unwrap().into_iter().map(|(r, _)| r).collect();
    assert_eq!(roles, ["talker", "codec", "voice", "codec_litert"]);
}

#[test]
fn an_unknown_role_is_refused_naming_it_and_the_engines_roles() {
    let listed = "its files are: model (optional), vae (optional), vae_encoder (optional)";
    let err = resolved(&mut latent(&["talker=t.gguf"])).unwrap_err();
    assert_eq!(
        err,
        format!("load.file: the fake-latent engine has no file role \"talker\"; {listed}")
    );
    // The token test engine is loaded from no file.
    let mut fake = Request {
        engine: "fake".into(),
        file: vec!["model=m.gguf".into()],
        ..Default::default()
    };
    assert_eq!(
        resolved(&mut fake).unwrap_err(),
        "load.file: the fake engine has no file role \"model\"; its files are: none"
    );
    // A role with an option of its own is given by that option.
    let err = resolved(&mut latent(&["vae=other.gguf"])).unwrap_err();
    assert_eq!(err, "load.file: the vae file is given by load.codec, not by load.file");
    let err = resolved(&mut latent(&["vae_encoder=a.gguf", "vae_encoder=b.gguf"])).unwrap_err();
    assert_eq!(err, "load.file: the vae_encoder file is given twice");
    for bad in ["vae_encoder", "=a.gguf", "vae_encoder="] {
        let err = resolved(&mut latent(&[bad])).unwrap_err();
        assert_eq!(err, format!("load.file: {bad:?} is not ROLE=PATH"));
    }
    // The same refusal from the options check every front end runs, under the option's key.
    let caps = ggtts_core::capabilities::Capabilities::of("fake-latent").unwrap();
    let options = ggtts_core::options::Options {
        load: latent(&["talker=t.gguf"]),
        ..Default::default()
    };
    let refusal = ggtts_core::options::check(&options, &caps).unwrap_err();
    assert_eq!(refusal.key, "load.file");
    assert!(refusal.message.ends_with(listed), "{}", refusal.message);
}

/// A required role that is not given is refused naming the role and the engine's roles, before anything is opened.
#[test]
fn a_missing_required_role_is_refused_naming_it_and_the_engines_roles() {
    let kitten = engines::row("kitten-tts-2").unwrap();
    let req = Request {
        engine: "kitten-tts-2".into(),
        model: Some("lm.gguf".into()),
        codec: Some("s3gen.gguf".into()),
        ..Default::default()
    };
    let given = req.files_given(kitten).unwrap();
    let missing = kitten
        .first_missing(|role| given.iter().any(|(r, _)| r == role))
        .unwrap();
    assert_eq!(
        missing,
        "the kitten-tts-2 engine needs its voice file (--voice), a reference voice JSON that ggtts-kitten prepare \
         writes; its files are: model, codec, voice"
    );
    // The loader says the same before it opens a file (a build with the engines).
    #[cfg(feature = "ggml")]
    assert_eq!(load(&req).err().unwrap(), missing);
}

/// An engine no device was measured with has no device profile: nothing is picked for it, its threads stay its
/// own default, and it runs the plain plan. A profile named for it is refused, naming the engines that have them.
#[test]
fn an_engine_without_device_profiles_gets_the_plain_plan_and_default_threads() {
    for engine in ["fake-latent", "kitten-tts-2"] {
        assert!(!profile::has_profiles(engine), "{engine}");
        let mut req = Request {
            engine: engine.into(),
            ..Default::default()
        };
        assert!(profile::apply_for(engine, &mut req).unwrap().is_none());
        assert_eq!(
            (req.threads, req.profile.as_deref(), req.device.as_deref()),
            (None, None, None)
        );
        assert!(!Tuning::of(&req).auto_batches(), "{engine}: no profile batches for it");
        req.profile = Some("auto".into());
        assert!(profile::apply_for(engine, &mut req).unwrap().is_none());
        req.profile = Some("android-cpu".into());
        assert_eq!(
            profile::apply_for(engine, &mut req).unwrap_err(),
            format!(
                "load.profile: the {engine} engine has no device profiles (they are measured for qwen3-tts); it \
                 keeps its own defaults (leave load.profile unset or auto)"
            )
        );
    }
    // Resolving the load leaves the same: no profile, no threads.
    let mut req = latent(&[]);
    resolved(&mut req).unwrap();
    assert_eq!((req.threads, req.profile), (None, None));

    // An engine with profiles is given one: the profile's name and its threads.
    for engine in ["qwen3-tts", "fake"] {
        assert!(profile::has_profiles(engine), "{engine}");
        let mut req = Request {
            engine: engine.into(),
            profile: Some("android-cpu".into()),
            ..Default::default()
        };
        let r = profile::apply_for(engine, &mut req).unwrap().expect("a profile");
        assert_eq!((r.profile, req.threads), ("android-cpu", Some(4)));
        assert!(Tuning::of(&req).auto_batches());
    }
    // Every profile belongs to an engine whose registry row takes its own profiles.
    for p in ggtts_models::profiles::PROFILES {
        assert_eq!(
            engines::row(p.engine).and_then(|r| r.device_profiles),
            Some(p.engine),
            "{}",
            p.name
        );
    }
}
