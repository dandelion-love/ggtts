//! Without the `ggml` feature this does nothing: the crate is then an empty shell, so the workspace builds with no
//! submodule and no C toolchain.
//!
//! With `ggml`, it builds ggml from source with CMake (static, CPU only, ggml's own defaults otherwise), links it,
//! and selects the bindings: the committed `src/bindings/x86_64-unknown-linux-gnu.rs`, or, with the `bindgen`
//! feature, bindings generated now from `wrapper.h` (needs libclang).
//!
//! Environment:
//! * `GGML_SRC`: a ggml source tree to build instead of the `ggml` submodule. It must be the pinned commit.
//! * `GGML_LIB_DIR`: link prebuilt static archives (`libggml.a`, `libggml-cpu.a`, `libggml-base.a`) from this
//!   directory instead of building. A parity check sets it to the reference's own ggml build, so both sides link
//!   the same compiled kernels.
//! * `GGML_CPU_ARM_ARCH`: passed to ggml's CMake as is, for an ARM build's `-march` (unset: ggml's default). The
//!   Android build's planted check sets `armv8-a+nosimd` to show its NEON check goes red. Setting it also turns the
//!   CPU variants below off, since ggml refuses both at once.
//! * `GGTTS_GGML_LLAMAFILE`, `GGTTS_GGML_CPU_KLEIDIAI` (`ON` or `OFF`): passed to ggml's CMake as `GGML_LLAMAFILE` and
//!   `GGML_CPU_KLEIDIAI` when set (unset: ggml's defaults as pinned, both off here), to measure those kernels (#722).
//! * `GGTTS_GGML_CPU_VARIANTS=off`: build arm64 Android as one static ggml for the baseline CPU, as before the
//!   variants.
//!
//! Android (`*-linux-android`, built with cargo-ndk): ggml links the NDK's libc++ (`c++_shared`), not libstdc++,
//! and is built without OpenMP, which the NDK does not ship as `gomp`; ggml then uses its own thread pool.
//!
//! macOS (`*-apple-darwin`): ggml's own defaults there add its Metal and BLAS backends and link Accelerate, and pick up
//! a Homebrew OpenMP when the build host has one. This crate links the CPU backend alone, so all four are off; ggml
//! uses its own thread pool. Set `MACOSX_DEPLOYMENT_TARGET` for the oldest macOS the build runs on.
//!
//! **CPU variants (arm64 Android).** One phone CPU has dot product and int8 matrix instructions, the next has
//! neither, and code compiled for the first crashes on the second. So `aarch64-linux-android` builds ggml as shared
//! libraries with its CPU backend in every Android variant ggml defines (`GGML_BACKEND_DL`,
//! `GGML_CPU_ALL_VARIANTS`: `libggml-cpu-android_armv8.0_1.so` up to `..._armv9.2_2.so`), and the crate picks the
//! best one for the running CPU when the first CPU backend is made (`cpu_backend_init`). The libraries are copied
//! to `ggml/` beside the build's artefacts (`target/aarch64-linux-android/release/ggml/`), where the packaging
//! scripts take them from; the crate is built with `cfg(ggml_cpu_dl)` and the variants' file names in
//! `GGTTS_GGML_CPU_VARIANT_FILES`. Every other target is built as before.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    // Declared whether or not `ggml` is on: the crate names the cfg in both cases.
    println!("cargo::rustc-check-cfg=cfg(ggml_cpu_dl)");
    #[cfg(feature = "ggml")]
    with_ggml::main();
}

#[cfg(feature = "ggml")]
mod with_ggml {
    use std::env;
    use std::path::{Path, PathBuf};

    /// The target the committed bindings were generated for.
    const COMMITTED_TARGET: &str = "x86_64-unknown-linux-gnu";

    /// Whether this build uses ggml's CPU variants: arm64 Android, building ggml here, with no `-march` of its own.
    fn cpu_variants() -> bool {
        println!("cargo:rerun-if-env-changed=GGTTS_GGML_CPU_VARIANTS");
        env::var("TARGET").unwrap() == "aarch64-linux-android"
            && env::var_os("GGML_LIB_DIR").is_none()
            && env::var_os("GGML_CPU_ARM_ARCH").is_none()
            && env::var("GGTTS_GGML_CPU_VARIANTS").as_deref() != Ok("off")
    }

    /// `ggml/` beside the build's artefacts (`target/<triple>/<profile>/ggml`), from `OUT_DIR`
    /// (`target/<triple>/<profile>/build/<crate>-<hash>/out`).
    fn shipped_dir() -> PathBuf {
        let out = PathBuf::from(env::var("OUT_DIR").unwrap());
        out.ancestors()
            .nth(3)
            .expect("OUT_DIR has a profile directory")
            .join("ggml")
    }

    pub fn main() {
        let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
        let src = env::var_os("GGML_SRC")
            .map(PathBuf::from)
            .unwrap_or_else(|| manifest.join("ggml"));
        println!("cargo:rerun-if-env-changed=GGML_SRC");
        println!("cargo:rerun-if-env-changed=GGML_LIB_DIR");
        println!("cargo:rerun-if-changed=wrapper.h");
        if !src.join("include/ggml.h").exists() {
            panic!(
                "ggml source not found at {}: run `git submodule update --init crates/ggtts-ggml-sys/ggml`, \
                 or set GGML_SRC to a checkout of ggml at the pinned commit",
                src.display()
            );
        }
        println!("cargo:include={}", src.join("include").display());

        if let Some(dir) = env::var_os("GGML_LIB_DIR") {
            let dir = PathBuf::from(dir);
            for lib in [
                "libggml.a",
                "libggml-cpu.a",
                "libggml-base.a",
                "ggml-cuda/libggml-cuda.a",
            ] {
                println!("cargo:rerun-if-changed={}", dir.join(lib).display());
            }
            println!("cargo:rustc-link-search=native={}", dir.display());
            // A CMake build of ggml puts the CUDA archive in a directory of its own.
            println!("cargo:rustc-link-search=native={}", dir.join("ggml-cuda").display());
        } else {
            build_ggml(&src);
        }
        link();
        bindings(&manifest, &src);
    }

    fn build_ggml(src: &Path) {
        let target = env::var("TARGET").unwrap();
        println!("cargo:rerun-if-env-changed=GGML_CPU_ARM_ARCH");
        println!("cargo:rerun-if-env-changed=GGML_PORTABLE");
        println!("cargo:rerun-if-env-changed=GGML_CUDA_ARCH");
        let mut cfg = cmake::Config::new(src);
        if env::var_os("GGML_PORTABLE").is_some() {
            cfg.define("GGML_NATIVE", "OFF");
            // The release does not ship or link NCCL. Do not let a build host's
            // installed NCCL silently add unresolved multi-GPU symbols.
            cfg.define("GGML_CUDA_NCCL", "OFF");
        }
        if target.contains("android") {
            cfg.define("GGML_OPENMP", "OFF");
        }
        if target.contains("apple") {
            println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
            for opt in ["GGML_METAL", "GGML_BLAS", "GGML_ACCELERATE", "GGML_OPENMP"] {
                cfg.define(opt, "OFF");
            }
        }
        if target.contains("msvc") {
            // The cmake crate sets CMAKE_<LANG>_FLAGS_RELEASE to its own flags (" -W0" here), which replaces CMake's
            // "/O2 /Ob2 /DNDEBUG". The Visual Studio generator then writes no optimization level, and newer CMake
            // writes it as disabled: the v0.1.0-rc.15 Windows archive's ggml ran 7.7x slower on one thread than the
            // same commit built with CMake 3.26, with identical output. GCC and Clang keep "-O3 -DNDEBUG" (the crate
            // leaves those alone), so only MSVC is given its release flags back, explicitly.
            for lang in ["C", "CXX"] {
                cfg.define(format!("CMAKE_{lang}_FLAGS_RELEASE"), "/O2 /Ob2 /DNDEBUG");
            }
        }
        if let Ok(arch) = env::var("GGML_CPU_ARM_ARCH") {
            cfg.define("GGML_CPU_ARM_ARCH", arch);
        }
        // Measurement switches (#722): ggml's own CPU options, passed through when set, defaults otherwise.
        for opt in ["GGML_LLAMAFILE", "GGML_CPU_KLEIDIAI"] {
            println!("cargo:rerun-if-env-changed=GGTTS_{opt}");
            if let Ok(v) = env::var(format!("GGTTS_{opt}")) {
                cfg.define(opt, v);
            }
        }
        let variants = cpu_variants();
        if variants {
            cfg.define("BUILD_SHARED_LIBS", "ON")
                .define("GGML_BACKEND_DL", "ON")
                .define("GGML_CPU_ALL_VARIANTS", "ON")
                .define("GGML_NATIVE", "OFF")
                // 16 KB pages, as the Rust side links (scripts/android_build.sh): a library aligned to 4 KB is
                // flagged or refused on a 16 KB-page device.
                .define("CMAKE_SHARED_LINKER_FLAGS", "-Wl,-z,max-page-size=16384")
                .define("CMAKE_MODULE_LINKER_FLAGS", "-Wl,-z,max-page-size=16384");
        } else {
            cfg.define("BUILD_SHARED_LIBS", "OFF");
        }
        let dst = cfg
            .profile("Release")
            // Leave out the cc crate's flags (-O level, -fPIC, sections), so ggml compiles with exactly the flags
            // its own CMake gives it, as the reference does.
            .no_default_flags(true)
            .define("GGML_BUILD_TESTS", "OFF")
            .define("GGML_BUILD_EXAMPLES", "OFF")
            .define("GGML_CUDA", if cfg!(feature = "cuda") { "ON" } else { "OFF" })
            // CUDA graphs: a graph computed again with the same nodes and data pointers (a replayed one) launches
            // as one CUDA graph instead of one kernel at a time. ggml's CMake leaves it off outside llama.cpp.
            .define("GGML_CUDA_GRAPHS", if cfg!(feature = "cuda") { "ON" } else { "OFF" })
            .define(
                "CMAKE_CUDA_ARCHITECTURES",
                env::var("GGML_CUDA_ARCH").unwrap_or_else(|_| "86".into()),
            )
            // Rust links position-independent executables.
            .define("CMAKE_POSITION_INDEPENDENT_CODE", "ON")
            .build();
        for dir in ["lib", "lib64"] {
            println!("cargo:rustc-link-search=native={}", dst.join(dir).display());
        }
        // A stale ggml/ from an earlier variant build must not reach a package built without variants.
        let shipped = shipped_dir();
        let _ = std::fs::remove_dir_all(&shipped);
        if variants {
            ship_variants(&dst, &shipped);
        }
    }

    /// Copy ggml's shared libraries to `shipped`, and give the crate the CPU variants' file names.
    fn ship_variants(dst: &Path, shipped: &Path) {
        std::fs::create_dir_all(shipped).expect("create the ggml/ directory");
        let mut libs = Vec::new();
        for dir in ["lib", "lib64", "bin"] {
            let Ok(entries) = std::fs::read_dir(dst.join(dir)) else {
                continue;
            };
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with("libggml") && name.ends_with(".so") {
                    std::fs::copy(e.path(), shipped.join(&name)).expect("copy a ggml library");
                    libs.push(name);
                }
            }
        }
        libs.sort();
        let variants: Vec<&str> = libs
            .iter()
            .map(String::as_str)
            .filter(|n| n.starts_with("libggml-cpu-"))
            .collect();
        for need in ["libggml.so", "libggml-base.so"] {
            assert!(
                libs.iter().any(|l| l == need),
                "the variant build did not produce {need} (found {libs:?})"
            );
        }
        assert!(
            variants.contains(&"libggml-cpu-android_armv8.0_1.so"),
            "the variant build has no baseline CPU variant (found {libs:?})"
        );
        println!("cargo:rustc-cfg=ggml_cpu_dl");
        println!("cargo:rustc-env=GGTTS_GGML_CPU_VARIANT_FILES={}", variants.join(","));
    }

    fn link() {
        if cpu_variants() {
            // Shared ggml: the registry and ggml-base; the CPU backend is a variant loaded at run time.
            println!("cargo:rustc-link-lib=dylib=ggml");
            println!("cargo:rustc-link-lib=dylib=ggml-base");
            println!("cargo:rustc-link-lib=dylib=c++_shared");
            println!("cargo:rustc-link-lib=dylib=m");
            println!("cargo:rustc-link-lib=dylib=log");
            return;
        }
        // Order matters for static linking: ggml (the backend registry), then the backends, then ggml-base.
        println!("cargo:rustc-link-lib=static=ggml");
        #[cfg(feature = "cuda")]
        {
            // CUDA_HOME (default /usr/local/cuda) for the runtime and cuBLAS; /usr/lib/wsl/lib holds libcuda under
            // WSL.
            let cuda = env::var("CUDA_HOME")
                .or_else(|_| env::var("CUDA_PATH"))
                .unwrap_or_else(|_| "/usr/local/cuda".into());
            println!("cargo:rerun-if-env-changed=CUDA_HOME");
            println!("cargo:rerun-if-env-changed=CUDA_PATH");
            println!("cargo:rustc-link-lib=static=ggml-cuda");
            if env::var("TARGET").unwrap().contains("windows") {
                println!("cargo:rustc-link-search=native={cuda}/lib/x64");
            } else {
                println!("cargo:rustc-link-search=native={cuda}/lib64");
                println!("cargo:rustc-link-search=native={cuda}/lib64/stubs");
                println!("cargo:rustc-link-search=native=/usr/lib/wsl/lib");
            }
            for lib in ["cudart", "cublas", "cublasLt", "cuda"] {
                println!("cargo:rustc-link-lib=dylib={lib}");
            }
        }
        println!("cargo:rustc-link-lib=static=ggml-cpu");
        println!("cargo:rustc-link-lib=static=ggml-base");
        let target = env::var("TARGET").unwrap();
        if target.contains("android") {
            // The NDK's C++ runtime; an app ships libc++_shared.so beside this library.
            println!("cargo:rustc-link-lib=dylib=c++_shared");
            println!("cargo:rustc-link-lib=dylib=m");
        } else if target.contains("linux") {
            println!("cargo:rustc-link-lib=dylib=stdc++");
            println!("cargo:rustc-link-lib=dylib=gomp");
            println!("cargo:rustc-link-lib=dylib=m");
        } else if target.contains("windows") {
            // ggml-cpu reads the CPU's name from the registry (RegOpenKeyExA and friends).
            println!("cargo:rustc-link-lib=dylib=advapi32");
        } else if target.contains("apple") {
            println!("cargo:rustc-link-lib=dylib=c++");
        }
    }

    #[cfg(not(feature = "bindgen"))]
    fn bindings(manifest: &Path, _src: &Path) {
        let target = env::var("TARGET").unwrap();
        if target != COMMITTED_TARGET {
            panic!(
                "no committed ggml bindings for {target} (only {COMMITTED_TARGET}); build with the `bindgen` \
                 feature, which needs libclang"
            );
        }
        let file = manifest.join("src/bindings").join(format!("{COMMITTED_TARGET}.rs"));
        println!("cargo:rerun-if-changed={}", file.display());
        let out = PathBuf::from(env::var("OUT_DIR").unwrap());
        std::fs::copy(&file, out.join("bindings.rs")).expect("copy the committed bindings");
    }

    #[cfg(feature = "bindgen")]
    fn bindings(manifest: &Path, src: &Path) {
        let _ = COMMITTED_TARGET;
        let out = PathBuf::from(env::var("OUT_DIR").unwrap());
        generate(manifest, src)
            .write_to_file(out.join("bindings.rs"))
            .expect("write the bindings");
    }

    /// The one bindgen configuration. `scripts/regenerate-bindings.sh` writes its output to `src/bindings/`.
    #[cfg(feature = "bindgen")]
    fn generate(manifest: &Path, src: &Path) -> bindgen::Bindings {
        bindgen::Builder::default()
            .header(manifest.join("wrapper.h").to_string_lossy())
            .clang_arg(format!("-I{}", src.join("include").display()))
            .allowlist_function("ggml_.*")
            .allowlist_function("gguf_.*")
            .allowlist_type("ggml_.*")
            .allowlist_type("gguf_.*")
            .allowlist_var("GGML_.*")
            .allowlist_var("GGUF_.*")
            .prepend_enum_name(false)
            .layout_tests(false)
            .generate()
            .expect("bindgen failed")
    }
}
