#![allow(clippy::unwrap_used)]
//! PRIORITY-AND gates are analysed as AND, as in OpenFTA. The number stays
//! OpenFTA's, but probability and Monte Carlo results say so (#186).

use ftar_core::analysis::{PRIORITY_AND_AS_AND, ProbabilityOptions, probability_report};
use ftar_core::montecarlo::{MonteCarloOptions, simulate};
use ftar_core::report::{
    failure_statistics_from_modes, monte_carlo_report_text, probability_report_text,
};
use ftar_core::text::parse_text;
use ftar_core::{PrimaryEventDb, Tree};

fn gate_of_two(kind: &str) -> (Tree, PrimaryEventDb) {
    let s = format!(
        "Gate: TOP\n- type: OR\n- inputs: G, C\n\
         \nGate: G\n- type: {kind}\n- inputs: A, B\n\
         \nEvent: A\n- model_type: Fixed\n- probability: 0.5\n- intensity: 0\n\
         \nEvent: B\n- model_type: Fixed\n- probability: 0.5\n- intensity: 0\n\
         \nEvent: C\n- model_type: Fixed\n- probability: 0.1\n- intensity: 0\n"
    );
    let d = parse_text(s.as_bytes()).unwrap();
    (d.tree, d.db)
}

#[test]
fn a_priority_and_keeps_openftas_number_and_says_so() {
    let (tree, db) = gate_of_two("PRIORITY_AND");
    let opts = ProbabilityOptions::default();
    let r = probability_report(&tree, &db, &opts).unwrap();
    // OpenFTA's number: P(A and B or C) = 0.25 + 0.1 - 0.025, every order of A and B.
    assert!((r.top - 0.325).abs() < 1e-12, "{}", r.top);
    assert!(r.priority_and_as_and);
    assert!(!r.xor_exclusive);
    let text = probability_report_text("pand", "t", &tree.primary_event_ids(), 1, &opts, &r);
    assert!(text.contains(PRIORITY_AND_AS_AND), "{text}");
}

#[test]
fn monte_carlo_notes_a_priority_and_simulated_as_and() {
    let (tree, db) = gate_of_two("PRIORITY_AND");
    let opts = MonteCarloOptions {
        trials: 1000,
        ..Default::default()
    };
    let r = simulate(&tree, &db, &opts).unwrap();
    assert!(r.priority_and_as_and);
    let text = monte_carlo_report_text("pand", "t", 1.0, &r, &failure_statistics_from_modes(&r));
    assert!(text.contains(PRIORITY_AND_AS_AND), "{text}");
}

#[test]
fn a_plain_and_carries_no_note() {
    let (tree, db) = gate_of_two("AND");
    let opts = ProbabilityOptions::default();
    let r = probability_report(&tree, &db, &opts).unwrap();
    assert!(!r.priority_and_as_and);
    let text = probability_report_text("and", "t", &tree.primary_event_ids(), 1, &opts, &r);
    assert!(!text.contains(PRIORITY_AND_AS_AND), "{text}");

    let mc = MonteCarloOptions {
        trials: 1000,
        ..Default::default()
    };
    let r = simulate(&tree, &db, &mc).unwrap();
    assert!(!r.priority_and_as_and);
    let text = monte_carlo_report_text("and", "t", 1.0, &r, &failure_statistics_from_modes(&r));
    assert!(!text.contains(PRIORITY_AND_AS_AND), "{text}");
}
