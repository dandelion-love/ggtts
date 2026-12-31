//! macOS records in a program the path its dylib names itself by. rustc leaves that as the build's own output path, so
//! a program linked against the packed library would look for it on the build host. Name it by rpath instead.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,@rpath/libggtts_ffi.dylib");
    }
}
