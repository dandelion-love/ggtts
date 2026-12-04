//! Whether this process can load an OpenCL driver (#853), asked the way LiteRT's GPU accelerator asks it.
//!
//! On Android, LiteRT's GPU accelerator runs on OpenCL when it can open a vendor OpenCL library, and otherwise falls
//! back to its OpenGL delegate with only a log line ("OpenCL not supported on this platform. Using OpenGL instead.").
//! That path has never been checked against ggml's output, and on a Galaxy Tab S9 its GPU memory grew from 1.19 GB to
//! 5.39 GB over one long read until the low-memory killer ended the app; on OpenCL the same read held 2.74 GB. So an
//! unnamed codec runtime does not take LiteRT where [`loadable`] is false, and a named GPU runtime warns.
//!
//! What it cannot see: a driver that opens but does not work (a stub `libOpenCL.so`, or one whose context creation
//! fails). LiteRT then still falls back to OpenGL, and nothing here notices; only its log line says so.
//!
//! An Android app reaches the vendor library only when its manifest declares it (`<uses-native-library>`, Android 12
//! and later); a shell process (the CLI under `adb shell`) reaches it either way.

/// The libraries LiteRT's OpenCL loader tries, in its order: the generic name, then the Pixel and automotive ones.
pub const LIBRARIES: [&str; 3] = ["libOpenCL.so", "libOpenCL-pixel.so", "libOpenCL-car.so"];

/// Whether one of [`LIBRARIES`] opens in this process. Only an Android build with LiteRT probes, once per process;
/// everywhere else LiteRT's GPU does not fall back to OpenGL this way, so the answer is `true`.
pub fn loadable() -> bool {
    #[cfg(all(feature = "litert", target_os = "android"))]
    {
        static LOADABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *LOADABLE.get_or_init(|| LIBRARIES.iter().any(|name| opens(name)))
    }
    #[cfg(not(all(feature = "litert", target_os = "android")))]
    {
        true
    }
}

#[cfg(all(feature = "litert", target_os = "android"))]
fn opens(name: &str) -> bool {
    let Ok(c) = std::ffi::CString::new(name) else {
        return false;
    };
    // SAFETY: dlopen with a valid C string; a handle it returns is closed at once, so nothing outlives this call.
    unsafe {
        let lib = libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
        if lib.is_null() {
            return false;
        }
        libc::dlclose(lib);
    }
    true
}

thread_local! {
    static FORCED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Test-only: make [`android_without_opencl`] true (or back) for loads on this thread, as on an Android device whose
/// process cannot load an OpenCL driver, so a desktop test sees the engine and the load step take that path.
#[doc(hidden)]
pub fn force_android_without_opencl(on: bool) {
    FORCED.with(|f| f.set(on));
}

/// Whether this load runs where LiteRT's GPU would fall back to OpenGL (#853): an Android build whose process cannot
/// load an OpenCL driver ([`loadable`]), or forced by [`force_android_without_opencl`]. Probes only on Android.
pub fn android_without_opencl() -> bool {
    FORCED.with(std::cell::Cell::get) || (cfg!(target_os = "android") && !loadable())
}

/// Whether `runtime`, named, is a LiteRT GPU runtime (#853), the ones that would run on OpenGL without OpenCL.
pub fn is_gpu_runtime(runtime: &str) -> bool {
    runtime.starts_with("litert-gpu")
}

/// The load notice when an unnamed runtime skips LiteRT for want of OpenCL.
pub const SKIPPED_NOTICE: &str = "codec_litert: no OpenCL driver this process can load, so LiteRT's GPU would run on \
     OpenGL (unchecked against ggml, and its memory grows over a long read); the codec decodes with ggml. Name \
     load.codec_runtime litert-gpu-fp16 to use LiteRT anyway";

/// The load warning when a named GPU runtime will run on OpenGL. The load step says it, once, for every front end.
pub const OPENGL_WARNING: &str = "codec_runtime: no OpenCL driver this process can load, so LiteRT's GPU runs on \
     OpenGL, which is unchecked against ggml and whose memory grows over a long read; used as named";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forced_state_is_per_thread_and_reversible() {
        let before = android_without_opencl();
        force_android_without_opencl(true);
        assert!(android_without_opencl());
        assert!(
            !std::thread::spawn(android_without_opencl).join().unwrap() || before,
            "another thread"
        );
        force_android_without_opencl(false);
        assert_eq!(android_without_opencl(), before);
    }

    #[test]
    fn the_gpu_runtimes_are_the_litert_gpu_ones() {
        assert!(is_gpu_runtime("litert-gpu") && is_gpu_runtime("litert-gpu-fp16"));
        assert!(!is_gpu_runtime("litert-cpu") && !is_gpu_runtime("ggml") && !is_gpu_runtime("auto"));
    }

    #[test]
    fn off_android_litert_the_probe_says_loadable() {
        if !cfg!(all(feature = "litert", target_os = "android")) {
            assert!(loadable());
        }
    }
}
