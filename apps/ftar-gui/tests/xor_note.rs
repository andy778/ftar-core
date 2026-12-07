//! The probability and Monte Carlo tabs say when a XOR gate was analysed as
//! exclusive OR (#177, #185, #201).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use eframe::egui::vec2;
use egui_kittest::{Harness, kittest::Queryable};
use ftar_gui::{App, Tab};

#[test]
fn probability_tab_notes_a_xor_analysed_as_exclusive_or() {
    // a temporary folder: running an analysis writes its report next to the tree
    let dir = std::env::temp_dir().join(format!("ftar_gui_xor_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ev = |id: &str| {
        format!("\nEvent: {id}\n- model_type: Fixed\n- probability: 0.5\n- intensity: 0\n")
    };
    std::fs::write(
        dir.join("xor.ftt"),
        format!(
            "Gate: TOP\n- type: XOR\n- inputs: A, B\n{}{}",
            ev("A"),
            ev("B")
        ),
    )
    .unwrap();

    let mut app = App::default();
    app.open(dir.join("xor.ftt"));
    app.tab = Tab::Probability;
    app.run_analysis();
    assert!(app.error.is_none(), "{:?}", app.error);
    assert!(app.prob.as_ref().unwrap().xor_exclusive);

    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_eframe(move |_| app);
    h.run();
    h.get_by_label_contains("XOR gates were analysed as exclusive OR");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn monte_carlo_tab_notes_a_xor_simulated_as_exclusive_or() {
    let dir = std::env::temp_dir().join(format!("ftar_gui_mc_xor_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let ev = |id: &str| {
        format!("\nEvent: {id}\n- model_type: Fixed\n- probability: 0.5\n- intensity: 0\n")
    };
    std::fs::write(
        dir.join("xor.ftt"),
        format!(
            "Gate: TOP\n- type: XOR\n- inputs: A, B\n{}{}",
            ev("A"),
            ev("B")
        ),
    )
    .unwrap();

    let mut app = App::default();
    app.open(dir.join("xor.ftt"));
    app.tab = Tab::MonteCarlo;
    app.trials = 1000;
    app.run_analysis();
    assert!(app.error.is_none(), "{:?}", app.error);
    assert!(app.mc.as_ref().unwrap().xor_exclusive);

    let mut h = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_eframe(move |_| app);
    h.run();
    h.get_by_label_contains("XOR gates were simulated as exclusive OR");
    std::fs::remove_dir_all(&dir).ok();
}
