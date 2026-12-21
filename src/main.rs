//! Lumen — the desktop program. Everything lives in the `lumen` library (src/lib.rs).
// The desktop app has its own window, so no console window on Windows.
#![cfg_attr(all(windows, feature = "app", not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> anyhow::Result<()> {
    lumen::desktop_main()
}
