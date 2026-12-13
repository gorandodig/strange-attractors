//! How the app presents itself to the OS: its name and icon.

use eframe::egui::IconData;

/// Window title, and on macOS the name in the app menu and About panel.
pub const APP_NAME: &str = "Strange attractors";

/// Dock, taskbar and window icon; also the source of the macOS bundle's `.icns`.
const ICON_PNG: &[u8] = include_bytes!("../assets/icon.png");

/// Without an icon eframe shows its own. The PNG is compiled in and covered by a test, so a
/// decode failure only costs the icon.
pub fn icon() -> Option<IconData> {
    eframe::icon_data::from_png_bytes(ICON_PNG)
        .inspect_err(|err| eprintln!("warning: app icon not set: {err}"))
        .ok()
}

/// winit names the app menu's About, Hide and Quit items after the process, which is the
/// binary's file name unless set before the event loop starts.
#[cfg(target_os = "macos")]
pub fn set_process_name() {
    use objc2_foundation::{NSProcessInfo, NSString};
    NSProcessInfo::processInfo().setProcessName(&NSString::from_str(APP_NAME));
}

#[cfg(test)]
mod tests {
    use super::ICON_PNG;

    #[test]
    fn embedded_icon_decodes_as_square_rgba() -> Result<(), String> {
        let icon = eframe::icon_data::from_png_bytes(ICON_PNG).map_err(|e| e.to_string())?;
        assert_eq!((icon.width, icon.height), (1024, 1024));
        assert_eq!(icon.rgba.len(), 1024 * 1024 * 4);
        Ok(())
    }
}
