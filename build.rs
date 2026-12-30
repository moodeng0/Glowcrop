//! Puts the logo, the version number and the notes for Windows into Glowcrop.exe.

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    println!("cargo:rerun-if-changed=assets/logo.ico");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let numbers = format!("VERSION_NUMBERS={},0", version.replace('.', ","));
    let text = format!("VERSION={version}");
    embed_resource::compile("assets/app.rc", [numbers.as_str(), text.as_str()]).manifest_required().unwrap();
}
