//! The application icon decodes (#211).
#![allow(clippy::unwrap_used)]

#[test]
fn the_app_icon_decodes() {
    let icon = ftar_gui::app_icon().unwrap();
    assert_eq!((icon.width, icon.height), (200, 200));
    assert_eq!(icon.rgba.len(), 200 * 200 * 4);
}
