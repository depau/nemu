//! `nemu_jit_host`: the phones can run compiled. The same condition as for `nemu-jit` in Cargo.toml.

fn main() {
    println!("cargo::rustc-check-cfg=cfg(nemu_jit_host)");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let known = matches!(os.as_str(), "linux" | "android" | "macos" | "windows")
        && matches!(arch.as_str(), "x86_64" | "aarch64")
        || arch == "wasm32";
    if known {
        println!("cargo::rustc-cfg=nemu_jit_host");
    }
}
