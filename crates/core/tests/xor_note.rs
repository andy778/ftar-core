#![allow(clippy::unwrap_used)]
//! XOR gates are analysed as OR, as in OpenFTA. The number stays OpenFTA's, but
//! the result says so instead of passing an OR's value off as exact (#177), in
//! Monte Carlo results too (#185).

use ftar_core::analysis::{ProbabilityOptions, XOR_AS_OR, probability_report};
use ftar_core::montecarlo::{MonteCarloOptions, simulate};
use ftar_core::report::{
    failure_statistics_from_modes, monte_carlo_report_text, probability_report_text,
};
use ftar_core::text::parse_text;
use ftar_core::{PrimaryEventDb, Tree};

fn gate_of_two(kind: &str) -> (Tree, PrimaryEventDb) {
    let s = format!(
        "Gate: TOP\n- type: {kind}\n- inputs: A, B\n\
         \nEvent: A\n- model_type: Fixed\n- probability: 0.5\n- intensity: 0\n\
         \nEvent: B\n- model_type: Fixed\n- probability: 0.5\n- intensity: 0\n"
    );
    let d = parse_text(s.as_bytes()).unwrap();
    (d.tree, d.db)
}

#[test]
fn a_xor_keeps_openftas_number_and_says_it_was_analysed_as_or() {
    let (tree, db) = gate_of_two("XOR");
    let r = probability_report(&tree, &db, &ProbabilityOptions::default()).unwrap();
    // OpenFTA's number: P(A or B), not P(exactly one) = 0.5.
    assert!((r.top - 0.75).abs() < 1e-12, "{}", r.top);
    assert!(r.xor_as_or);
    let opts = ProbabilityOptions::default();
    let text = probability_report_text("xor", "t", &tree.primary_event_ids(), 1, &opts, &r);
    assert!(text.contains(XOR_AS_OR), "{text}");
}

#[test]
fn a_xor_below_the_top_is_noted_too() {
    let s = "Gate: TOP\n- type: AND\n- inputs: G, C\n\
             \nGate: G\n- type: XOR\n- inputs: A, B\n\
             \nEvent: A\n- model_type: Fixed\n- probability: 0.5\n- intensity: 0\n\
             \nEvent: B\n- model_type: Fixed\n- probability: 0.5\n- intensity: 0\n\
             \nEvent: C\n- model_type: Fixed\n- probability: 0.5\n- intensity: 0\n";
    let d = parse_text(s.as_bytes()).unwrap();
    let r = probability_report(&d.tree, &d.db, &ProbabilityOptions::default()).unwrap();
    assert!(r.xor_as_or);
}

#[test]
fn trees_without_a_xor_carry_no_note() {
    let (tree, db) = gate_of_two("OR");
    let r = probability_report(&tree, &db, &ProbabilityOptions::default()).unwrap();
    assert!(!r.xor_as_or);
    let opts = ProbabilityOptions::default();
    let text = probability_report_text("or", "t", &tree.primary_event_ids(), 1, &opts, &r);
    assert!(!text.contains(XOR_AS_OR), "{text}");
}

/// Monte Carlo samples the same cut sets, so a XOR is simulated as OR too (#185).
#[test]
fn monte_carlo_notes_a_xor_simulated_as_or() {
    let (tree, db) = gate_of_two("XOR");
    let opts = MonteCarloOptions {
        trials: 10_000,
        ..Default::default()
    };
    let r = simulate(&tree, &db, &opts).unwrap();
    // About 0.75, OpenFTA's number, not the 0.5 of a true exclusive OR.
    assert!((r.probability - 0.75).abs() < 0.05, "{}", r.probability);
    assert!(r.xor_as_or);
    let text = monte_carlo_report_text("xor", "t", 1.0, &r, &failure_statistics_from_modes(&r));
    assert!(text.contains(XOR_AS_OR), "{text}");

    let (tree, db) = gate_of_two("OR");
    let r = simulate(&tree, &db, &opts).unwrap();
    assert!(!r.xor_as_or);
    let text = monte_carlo_report_text("or", "t", 1.0, &r, &failure_statistics_from_modes(&r));
    assert!(!text.contains(XOR_AS_OR), "{text}");
}
