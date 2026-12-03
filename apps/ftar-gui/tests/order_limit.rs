//! The probability tab says when the order limit left out cut sets (#176).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use eframe::egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use ftar_gui::{App, Tab};

#[test]
fn probability_tab_shows_the_order_limit_note() {
    // a copy: running an analysis writes its report next to the tree
    let dir = std::env::temp_dir().join(format!("ftar_gui_order_limit_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/examples/sump-from-code.ftt"
    );
    std::fs::copy(src, dir.join("sump.ftt")).unwrap();

    let mut app = App::default();
    app.open(dir.join("sump.ftt"));
    app.tab = Tab::Probability;
    app.order = 1;
    app.run_analysis();
    assert!(app.error.is_none(), "{:?}", app.error);
    assert_eq!(app.prob.as_ref().unwrap().order_limited, Some(1));

    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_eframe(move |_| app);
    h.run();
    h.get_by_label_contains("The order limit 1 left out larger cut sets");
    std::fs::remove_dir_all(&dir).ok();
}
