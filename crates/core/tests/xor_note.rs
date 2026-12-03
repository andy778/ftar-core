#![allow(clippy::unwrap_used)]
//! XOR gates are analysed as OR, as in OpenFTA. The number stays OpenFTA's, but
//! the result says so instead of passing an OR's value off as exact (#177).

use ftar_core::analysis::{ProbabilityOptions, XOR_AS_OR, probability_report};
use ftar_core::report::probability_report_text;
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
