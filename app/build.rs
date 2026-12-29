fn main() {
    // An 8 MB main-thread stack on Windows, as macOS and Linux have; Windows' default 1 MB
    // overflowed in 0.4.0 when the page first called in (#120).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
            Ok("msvc") => println!("cargo:rustc-link-arg-bins=/STACK:8388608"),
            Ok("gnu") => println!("cargo:rustc-link-arg-bins=-Wl,--stack,8388608"),
            _ => {}
        }
    }
    #[cfg(feature = "desktop")]
    tauri_build::build()
}
