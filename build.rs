//! On macOS, embeds `packaging/macos/Info.plist` in the binary's `__TEXT,__info_plist`
//! section, which AppKit reads as the main bundle's info dictionary when the binary runs outside
//! an `.app`, so the About panel shows the app's name and version; the bundle copies the same
//! file.

use std::{env, fs, io, path::PathBuf};

const TEMPLATE: &str = "packaging/macos/Info.plist";

fn main() -> io::Result<()> {
    println!("cargo::rerun-if-changed={TEMPLATE}");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return Ok(());
    }
    let version = env::var("CARGO_PKG_VERSION").map_err(io::Error::other)?;
    let out_dir = env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR not set"))?;
    let plist = PathBuf::from(out_dir).join("Info.plist");
    fs::write(
        &plist,
        fs::read_to_string(TEMPLATE)?.replace("@VERSION@", &version),
    )?;
    println!(
        "cargo::rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}",
        plist.display()
    );
    Ok(())
}
