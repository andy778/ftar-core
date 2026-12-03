//! The probability tab says when the inclusion-exclusion expansion stopped at
//! its work budget (#175) instead of hanging.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use eframe::egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use ftar_gui::{App, Tab};

#[test]
fn probability_tab_shows_the_stop() {
    // a temporary folder: running an analysis writes its report next to the tree
    let dir = std::env::temp_dir().join(format!("ftar_gui_budget_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ids: Vec<String> = (0..40).map(|i| format!("E{i}")).collect();
    let mut s = format!("Gate: TOP\n- type: OR\n- inputs: {}\n", ids.join(", "));
    for id in &ids {
        s += &format!("\nEvent: {id}\n- model_type: Fixed\n- probability: 0.01\n- intensity: 0\n");
    }
    std::fs::write(dir.join("or40.ftt"), s).unwrap();

    let mut app = App::default();
    app.open(dir.join("or40.ftt"));
    app.tab = Tab::Probability;
    app.run_analysis();
    assert!(app.error.is_none(), "{:?}", app.error);
    assert_eq!(app.prob.as_ref().unwrap().stopped.unwrap().term, 8);

    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_eframe(move |_| app);
    h.run();
    h.get_by_label_contains("Stopped after 7 terms: term 8");
    std::fs::remove_dir_all(&dir).ok();
}
