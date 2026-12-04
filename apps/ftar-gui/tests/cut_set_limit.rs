//! The GUI shows an error for a tree with too many cut sets (#178) instead of
//! running out of memory.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use ftar_gui::{App, Tab};

#[test]
fn too_many_cut_sets_is_an_error_in_the_gui() {
    // a temporary folder: running an analysis writes its report next to the tree
    let dir = std::env::temp_dir().join(format!("ftar_gui_cutset_limit_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let gates: Vec<String> = (0..7).map(|i| format!("G{i}")).collect();
    let mut s = format!("Gate: TOP\n- type: AND\n- inputs: {}\n", gates.join(", "));
    for g in &gates {
        let ids: Vec<String> = (0..10).map(|j| format!("{g}_{j}")).collect();
        s += &format!("\nGate: {g}\n- type: OR\n- inputs: {}\n", ids.join(", "));
    }
    for g in &gates {
        for j in 0..10 {
            s += &format!(
                "\nEvent: {g}_{j}\n- model_type: Fixed\n- probability: 0.1\n- intensity: 0\n"
            );
        }
    }
    std::fs::write(dir.join("andor.ftt"), s).unwrap();

    let mut app = App::default();
    app.open(dir.join("andor.ftt"));
    assert!(app.error.is_none(), "{:?}", app.error);
    for tab in [Tab::CutSets, Tab::Probability] {
        app.tab = tab;
        app.run_analysis();
        let e = app.error.take().expect("an error");
        assert!(e.contains("too large"), "{e}");
    }
    std::fs::remove_dir_all(&dir).ok();
}
