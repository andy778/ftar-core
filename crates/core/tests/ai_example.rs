#![allow(clippy::unwrap_used)]
//! The tree in docs/AI-EXAMPLE.md still gives the numbers the page states.

use std::path::Path;

use ftar_core::analysis;
use ftar_core::project::Project;

#[test]
fn sump_pump_example_matches_the_hand_calculation() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/sump-pump.ftt");
    let p = Project::load(file).unwrap();
    assert_eq!(analysis::minimal_cut_sets(&p.tree).unwrap().len(), 10);

    let r = analysis::probability_report(&p.tree, &p.db, &Default::default()).unwrap();
    let main = 1.0 - 0.90 * 0.98 * 0.97;
    let backup = 1.0 - 0.95 * 0.98 * 0.99;
    let exact = 1.0 - (1.0 - 0.005) * (1.0 - main * backup);
    assert!((r.top - exact).abs() < 1e-12, "{} != {exact}", r.top);
    assert!((r.top - 0.016256).abs() < 5e-7, "{}", r.top);
}

#[test]
fn code_derived_example_matches_the_hand_calculation() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/sump-from-code.ftt");
    let p = Project::load(file).unwrap();
    let cs = analysis::minimal_cut_sets(&p.tree).unwrap();
    assert_eq!(cs.len(), 6);
    // Reading the code turns a main pump failure into a single point of failure.
    assert!(cs.contains(&analysis::CutSet::new(["MAIN_PUMP"])));

    let r = analysis::probability_report(&p.tree, &p.db, &Default::default()).unwrap();
    let backup = 1.0 - 0.95 * 0.98;
    let exact = 1.0 - 0.995 * 0.99 * 0.998 * 0.98 * (1.0 - 0.1 * backup);
    assert!((r.top - exact).abs() < 1e-12, "{} != {exact}", r.top);
    assert!((r.top - 0.043229).abs() < 5e-7, "{}", r.top);
}
