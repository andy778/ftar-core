//! ftar-gui: egui front end for ftar-core.
//!
//! * [`App`] holds the state and every user operation (headless, testable)
//! * `ui` draws it with egui; the tree drawing comes from `ftar_render::scene`

mod app;
mod crash;
mod desktop;
mod help;
pub use help::HelpState;
mod ped;
mod prefs_ui;
mod preview;
mod time_view;
mod toolbar;
mod ui;

use std::path::PathBuf;

pub use app::{App, Clip, Pending, Tab, ctime_text};
use eframe::egui;
pub use ped::PedWindow;
pub use preview::PrintPreview;
pub use time_view::{
    ChartShape, Curve, TimeView, chart_for, chart_points, chart_shape, fmt_time, gate_title,
};
pub use ui::browser_command;

/// The application icon (`assets/icon.png`, see ATTRIBUTION.toml); `None`
/// if it does not decode, and the platform's default icon is used.
pub fn app_icon() -> Option<egui::IconData> {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).ok()
}

/// The main window: 1280 by 800, with [`app_icon`].
pub fn native_options() -> eframe::NativeOptions {
    let v = egui::ViewportBuilder::default().with_inner_size([1280.0, 800.0]);
    eframe::NativeOptions {
        viewport: match app_icon() {
            Some(icon) => v.with_icon(icon),
            None => v,
        },
        ..Default::default()
    }
}

/// Start the desktop app, optionally opening `path`.
pub fn run(path: Option<PathBuf>) -> eframe::Result {
    crash::install_panic_hook();
    eframe::run_native(
        "ftar - fault tree analysis",
        native_options(),
        Box::new(move |_cc| {
            let mut app = App::default();
            if let Some(p) = ftar_render::Preferences::default_path() {
                app.use_prefs_file(p);
            }
            if let Some(p) = path {
                app.open(p);
            }
            Ok(Box::new(app))
        }),
    )
}
