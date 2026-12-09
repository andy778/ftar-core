//! Windows builds only:
//! * Windows gives the main thread 1 MiB of stack, Linux and macOS 8 MiB.
//!   Trees up to `ftar_core::model::MAX_DEPTH` levels are walked recursively,
//!   so give the Windows binaries the same 8 MiB.
//! * Embed the application icon in `ftar-gui.exe`, so Explorer, shortcuts and
//!   the taskbar show it before the window opens (#213). Other targets get it
//!   from their package (`packaging/`) and the window (`app_icon`).

const ICON: &str = "../../packaging/icons/ftar.ico";

fn main() -> std::io::Result<()> {
    const STACK: u32 = 8 * 1024 * 1024;
    println!("cargo:rerun-if-changed={ICON}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        match std::env::var("CARGO_CFG_TARGET_ENV").as_deref() {
            Ok("msvc") => println!("cargo:rustc-link-arg-bins=/STACK:{STACK}"),
            Ok("gnu") => println!("cargo:rustc-link-arg-bins=-Wl,--stack,{STACK}"),
            _ => {}
        }
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ICON);
        res.compile()?;
    }
    Ok(())
}
