//! Embeds the Windows application icon into the executable.
//!
//! GPUI's Windows backend loads the window class icon from resource id 1.
//! The resource file next to this one carries the icon, so the binary has a
//! proper icon in Explorer and the taskbar. GPUI supplies its own DPI manifest.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    println!("cargo:rerun-if-changed=bundle/windows/ferrispass.rc");
    println!("cargo:rerun-if-changed=bundle/windows/ferrispass.ico");
    embed_resource::compile_for(
        "bundle/windows/ferrispass.rc",
        ["ferrispass"],
        embed_resource::NONE,
    )
    .manifest_required()
    .unwrap();
}
