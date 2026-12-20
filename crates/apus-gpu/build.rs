#[cfg(feature = "vulkan")]
fn main() {
    use std::env;
    use std::fs;
    use std::path::PathBuf;

    println!("cargo:rerun-if-changed=shaders/quad.wgsl");

    let wgsl = fs::read_to_string("shaders/quad.wgsl").expect("read shaders/quad.wgsl");
    let module = naga::front::wgsl::parse_str(&wgsl).unwrap_or_else(|err| {
        panic!("WGSL parse failed:\n{}", err.emit_to_string(&wgsl));
    });

    let info =
        naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::PUSH_CONSTANT)
            .validate(&module)
            .unwrap_or_else(|err| {
                panic!("WGSL validation failed:\n{}", err.emit_to_string(&wgsl));
            });

    let options = naga::back::spv::Options {
        lang_version: (1, 3),
        flags: naga::back::spv::WriterFlags::empty(),
        ..Default::default()
    };

    let words = naga::back::spv::write_vec(&module, &info, &options, None).expect("SPIR-V codegen failed");

    let mut bytes = Vec::with_capacity(words.len() * 4);
    for w in words {
        bytes.extend_from_slice(&w.to_le_bytes());
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    fs::write(out_dir.join("quad.spv"), bytes).expect("write quad.spv");
}

#[cfg(not(feature = "vulkan"))]
fn main() {}
