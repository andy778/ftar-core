//! The application icon decodes and the main window uses it (#211).
#![allow(clippy::unwrap_used)]

use eframe::egui::vec2;

#[test]
fn the_app_icon_decodes() {
    let icon = ftar_gui::app_icon().unwrap();
    assert_eq!((icon.width, icon.height), (200, 200));
    assert_eq!(icon.rgba.len(), 200 * 200 * 4);
}

#[test]
fn the_main_window_has_the_icon_and_its_size() {
    let v = ftar_gui::native_options().viewport;
    assert_eq!(v.icon.as_deref(), ftar_gui::app_icon().as_ref());
    assert!(v.icon.is_some());
    assert_eq!(v.inner_size, Some(vec2(1280.0, 800.0)));
}
