//! Whether this process can load an OpenCL driver (#853), asked the way LiteRT's GPU accelerator asks it.
//!
//! On Android, LiteRT's GPU accelerator runs on OpenCL when it can open a vendor OpenCL library, and otherwise falls
//! back to its OpenGL delegate with only a log line ("OpenCL not supported on this platform. Using OpenGL instead.").
//! That path has never been checked against ggml's output, and on a Galaxy Tab S9 its GPU memory grew from 1.19 GB to
//! 5.39 GB over one long read until the low-memory killer ended the app; on OpenCL the same read held 2.74 GB. So an
//! unnamed codec runtime does not take LiteRT where [`loadable`] is false, and a named GPU runtime warns.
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

/// Whether an unnamed codec runtime tries LiteRT (#853): it can run (`usable`), and on Android an OpenCL driver
/// loads, since without one LiteRT's GPU would run on OpenGL.
pub fn auto_takes_litert(usable: bool, android: bool, opencl: bool) -> bool {
    usable && (!android || opencl)
}

/// Whether a named LiteRT runtime is about to run on OpenGL (#853): a GPU runtime on Android with no OpenCL driver.
/// It is still used as named; the load warns.
pub fn named_runs_on_opengl(runtime: &str, android: bool, opencl: bool) -> bool {
    runtime.starts_with("litert-gpu") && android && !opencl
}

/// The load notice when an unnamed runtime skips LiteRT for want of OpenCL.
pub const SKIPPED_NOTICE: &str = "codec_litert: no OpenCL driver this process can load, so LiteRT's GPU would run on \
     OpenGL (unchecked against ggml, and its memory grows over a long read); the codec decodes with ggml. Name \
     load.codec_runtime litert-gpu-fp16 to use LiteRT anyway";

/// The load warning when a named GPU runtime will run on OpenGL.
pub const OPENGL_WARNING: &str = "codec_runtime: no OpenCL driver this process can load, so LiteRT's GPU runs on \
     OpenGL, which is unchecked against ggml and whose memory grows over a long read; used as named";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unnamed_runtime_skips_litert_on_android_without_opencl() {
        assert!(!auto_takes_litert(true, true, false), "Android, no OpenCL");
        assert!(auto_takes_litert(true, true, true), "Android with OpenCL");
        assert!(auto_takes_litert(true, false, false), "a desktop is unchanged");
        assert!(!auto_takes_litert(false, true, true), "LiteRT not usable");
    }

    #[test]
    fn a_named_gpu_runtime_warns_and_is_kept() {
        for r in ["litert-gpu", "litert-gpu-fp16"] {
            assert!(named_runs_on_opengl(r, true, false), "{r}");
            assert!(!named_runs_on_opengl(r, true, true), "{r} with OpenCL");
            assert!(!named_runs_on_opengl(r, false, false), "{r} on a desktop");
        }
        assert!(!named_runs_on_opengl("litert-cpu", true, false));
        assert!(!named_runs_on_opengl("ggml", true, false));
    }

    #[test]
    fn off_android_litert_the_probe_says_loadable() {
        if !cfg!(all(feature = "litert", target_os = "android")) {
            assert!(loadable());
        }
    }
}
