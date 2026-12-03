#![allow(clippy::unwrap_used)]
//! The tree in docs/AI-EXAMPLE.md still gives the numbers the page states.

use std::path::Path;

use ftar_core::analysis::{minimal_cut_sets, probability_report, ProbabilityOptions};
use ftar_core::project::Project;

#[test]
fn sump_pump_example_matches_the_hand_calculation() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/sump-pump.ftt");
    let p = Project::load(file).unwrap();
    assert_eq!(minimal_cut_sets(&p.tree).unwrap().len(), 10);

    let r = probability_report(&p.tree, &p.db, &ProbabilityOptions::default()).unwrap();
    let main = 1.0 - 0.90 * 0.98 * 0.97;
    let backup = 1.0 - 0.95 * 0.98 * 0.99;
    let exact = 1.0 - (1.0 - 0.005) * (1.0 - main * backup);
    assert!((r.top - exact).abs() < 1e-12, "{} != {exact}", r.top);
    assert!((r.top - 0.016256).abs() < 5e-7, "{}", r.top);
}
