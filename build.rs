//! On macOS, embeds `packaging/macos/Info.plist` in the binary's `__TEXT,__info_plist`
//! section, which AppKit reads as the main bundle's info dictionary when the binary runs outside
//! an `.app`, so the About panel shows the app's name and version; the bundle copies the same
//! file.
//!
//! The embedded copy drops `CFBundleIconFile`. Outside a bundle AppKit treats the binary's
//! directory as the bundle, finds no icon file there and shows that folder's icon in the About
//! panel instead of the one eframe sets at runtime.

use std::{env, fs, io, path::PathBuf};

const TEMPLATE: &str = "packaging/macos/Info.plist";
const ICON_ENTRY: &str = "\t<key>CFBundleIconFile</key>\n\t<string>AppIcon</string>\n";

fn main() -> io::Result<()> {
    println!("cargo::rerun-if-changed={TEMPLATE}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return Ok(());
    }
    let version = env::var("CARGO_PKG_VERSION").map_err(io::Error::other)?;
    let out_dir = env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR not set"))?;
    let plist = PathBuf::from(out_dir).join("Info.plist");
    let template = fs::read_to_string(TEMPLATE)?;
    if !template.contains(ICON_ENTRY) {
        return Err(io::Error::other(format!(
            "{TEMPLATE}: CFBundleIconFile entry not found; update build.rs"
        )));
    }
    let embedded = template
        .replace(ICON_ENTRY, "")
        .replace("@VERSION@", &version);
    fs::write(&plist, embedded)?;
    println!(
        "cargo::rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}",
        plist.display()
    );
    Ok(())
}
