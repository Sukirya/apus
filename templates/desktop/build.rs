use std::{env, path::PathBuf, process::Command};

fn main() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-arg=/STACK:8388608");
    }
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app.js");
    let status = Command::new("node")
        .args(["frontend/build.mjs", "frontend/src/main.tsx"])
        .arg(output)
        .status()
        .expect("Install Node.js to build the frontend");
    assert!(status.success(), "Failed to compile frontend/src/main.tsx");
}
