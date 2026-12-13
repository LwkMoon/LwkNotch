//! Embeds the app icon, version info and manifest into lwknotch.exe.

fn main() {
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let mut parts: Vec<&str> = version.split(['.', '-']).take(3).collect();
    while parts.len() < 3 {
        parts.push("0");
    }
    let comma = format!("{},{},{},0", parts[0], parts[1], parts[2]);
    let assets = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets");
    let assets = assets.to_string_lossy().replace('\\', "/");
    for f in ["lwknotch.rc", "lwknotch.ico", "lwknotch.manifest"] {
        println!("cargo:rerun-if-changed=assets/{f}");
    }
    let template = std::fs::read_to_string("assets/lwknotch.rc").unwrap();
    let rc = template.replace("@ASSETS@", &assets).replace("@VERSION_COMMA@", &comma).replace("@VERSION@", &version);
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("lwknotch.rc");
    std::fs::write(&out, rc).unwrap();
    embed_resource::compile(&out, embed_resource::NONE).manifest_required().unwrap();
}
