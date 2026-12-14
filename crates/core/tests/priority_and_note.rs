#![allow(clippy::unwrap_used)]
//! PRIORITY-AND gates are analysed in order: the gate occurs only when its
//! inputs fail from left to right. OpenFTA reads them as AND; probability and
//! Monte Carlo results say which reading they used (#186).

use ftar_core::analysis::{
    PRIORITY_AND_AS_AND, PRIORITY_AND_ORDERED, PRIORITY_AND_ORDERED_MC, PriorityAndReading,
    ProbabilityOptions, Unordered, probability_report,
};
use ftar_core::montecarlo::{MonteCarloOptions, simulate};
use ftar_core::report::{
    failure_statistics_from_modes, monte_carlo_report_text, probability_report_text,
};
use ftar_core::text::parse_text;
use ftar_core::{PrimaryEventDb, Tree};

fn event(id: &str, p: f64) -> String {
    format!("\nEvent: {id}\n- model_type: Fixed\n- probability: {p}\n- intensity: 0\n")
}

fn parse(s: &str) -> (Tree, PrimaryEventDb) {
    let d = parse_text(s.as_bytes()).unwrap();
    (d.tree, d.db)
}

/// TOP = G or C, G = kind(A, B).
fn gate_of_two(kind: &str) -> (Tree, PrimaryEventDb) {
    parse(&format!(
        "Gate: TOP\n- type: OR\n- inputs: G, C\n\
         \nGate: G\n- type: {kind}\n- inputs: A, B\n{}{}{}",
        event("A", 0.5),
        event("B", 0.5),
        event("C", 0.1)
    ))
}

/// A PRIORITY-AND alone, inputs in the order given.
fn pand(inputs: &str, a: f64, b: f64) -> (Tree, PrimaryEventDb) {
    parse(&format!(
        "Gate: TOP\n- type: PRIORITY_AND\n- inputs: {inputs}\n{}{}",
        event("A", a),
        event("B", b)
    ))
}

/// P(Ta <= Tb <= 1) for exponential times that give `pa` and `pb` at 1.
fn in_order(pa: f64, pb: f64) -> f64 {
    let (la, lb) = (-(1.0 - pa).ln(), -(1.0 - pb).ln());
    la / (la + lb) * (1.0 - (-(la + lb)).exp()) - (-lb).exp() * (1.0 - (-la).exp())
}

fn mc(tree: &Tree, db: &PrimaryEventDb, trials: u64) -> ftar_core::montecarlo::MonteCarloReport {
    let opts = MonteCarloOptions {
        trials,
        ..Default::default()
    };
    simulate(tree, db, &opts).unwrap()
}

#[test]
fn the_order_of_the_inputs_changes_the_value() {
    // The reported case: events of 0.1 and 0.5 gave the AND's 0.05 either way.
    let opts = ProbabilityOptions::default();
    let (t, db) = pand("A, B", 0.1, 0.5);
    let a_first = probability_report(&t, &db, &opts).unwrap();
    let (t, db) = pand("B, A", 0.1, 0.5);
    let b_first = probability_report(&t, &db, &opts).unwrap();
    assert_eq!(a_first.priority_and, Some(PriorityAndReading::Ordered));
    assert!(a_first.exact);
    assert!((a_first.top - 0.022_571).abs() < 1e-6, "{}", a_first.top);
    assert!((b_first.top - 0.027_429).abs() < 1e-6, "{}", b_first.top);
    assert!((a_first.top + b_first.top - 0.05).abs() < 1e-9);
    // The cut sets still read the gate as AND.
    assert_eq!(a_first.cut_sets.len(), 1);
    assert!((a_first.cut_sets[0].1 - 0.05).abs() < 1e-12);
}

#[test]
fn monte_carlo_simulates_the_order() {
    for (inputs, want) in [("A, B", in_order(0.1, 0.5)), ("B, A", in_order(0.5, 0.1))] {
        let (t, db) = pand(inputs, 0.1, 0.5);
        let r = mc(&t, &db, 200_000);
        assert!(r.priority_and_ordered);
        // Within four standard errors of the exact value.
        assert!(
            (r.probability - want).abs() < 4.0 * r.std_error,
            "{inputs}: {} +/- {} vs {want}",
            r.probability,
            r.std_error
        );
    }
}

#[test]
fn monte_carlo_agrees_with_the_analysis_on_a_larger_tree() {
    // TOP = C or PAND(A or D, B): the gate's first input is a gate.
    let (t, db) = parse(&format!(
        "Gate: TOP\n- type: OR\n- inputs: C, G\n\
         \nGate: G\n- type: PRIORITY_AND\n- inputs: H, B\n\
         \nGate: H\n- type: OR\n- inputs: A, D\n{}{}{}{}",
        event("A", 0.2),
        event("B", 0.3),
        event("C", 0.05),
        event("D", 0.1)
    ));
    let exact = probability_report(&t, &db, &ProbabilityOptions::default()).unwrap();
    let g = in_order(1.0 - 0.8 * 0.9, 0.3);
    assert!(
        (exact.top - (0.05 + g - 0.05 * g)).abs() < 1e-8,
        "{}",
        exact.top
    );
    let r = mc(&t, &db, 200_000);
    assert!(
        (r.probability - exact.top).abs() < 4.0 * r.std_error,
        "{} +/- {} vs {}",
        r.probability,
        r.std_error,
        exact.top
    );
}

#[test]
fn a_priority_and_says_it_was_analysed_in_order() {
    let (tree, db) = gate_of_two("PRIORITY_AND");
    let opts = ProbabilityOptions::default();
    let r = probability_report(&tree, &db, &opts).unwrap();
    // Equal events: one order in two, P = 0.125 + 0.1 - 0.0125.
    assert!((r.top - 0.2125).abs() < 1e-8, "{}", r.top);
    assert_eq!(r.priority_and, Some(PriorityAndReading::Ordered));
    let text = probability_report_text("pand", "t", &tree.primary_event_ids(), 1, &opts, &r);
    assert!(text.contains(PRIORITY_AND_ORDERED), "{text}");

    let r = mc(&tree, &db, 1000);
    assert!(r.priority_and_ordered);
    let text = monte_carlo_report_text("pand", "t", 1.0, &r, &failure_statistics_from_modes(&r));
    assert!(text.contains(PRIORITY_AND_ORDERED_MC), "{text}");
}

#[test]
fn shared_inputs_fall_back_to_and_and_say_so() {
    // TOP = PAND(A, B) or A: A is also outside the gate.
    let (tree, db) = parse(&format!(
        "Gate: TOP\n- type: OR\n- inputs: G, A\n\
         \nGate: G\n- type: PRIORITY_AND\n- inputs: A, B\n{}{}",
        event("A", 0.5),
        event("B", 0.5)
    ));
    let opts = ProbabilityOptions::default();
    let r = probability_report(&tree, &db, &opts).unwrap();
    assert_eq!(
        r.priority_and,
        Some(PriorityAndReading::AsAnd(Unordered::Dependent))
    );
    assert!((r.top - 0.5).abs() < 1e-12, "{}", r.top);
    let text = probability_report_text("pand", "t", &tree.primary_event_ids(), 1, &opts, &r);
    assert!(text.contains(PRIORITY_AND_AS_AND), "{text}");
}

#[test]
fn a_plain_and_carries_no_note() {
    let (tree, db) = gate_of_two("AND");
    let opts = ProbabilityOptions::default();
    let r = probability_report(&tree, &db, &opts).unwrap();
    assert_eq!(r.priority_and, None);
    assert!((r.top - 0.325).abs() < 1e-12, "{}", r.top);
    let text = probability_report_text("and", "t", &tree.primary_event_ids(), 1, &opts, &r);
    assert!(!text.contains("PRIORITY-AND"), "{text}");

    let r = mc(&tree, &db, 1000);
    assert!(!r.priority_and_ordered);
    let text = monte_carlo_report_text("and", "t", 1.0, &r, &failure_statistics_from_modes(&r));
    assert!(!text.contains("PRIORITY-AND"), "{text}");
}

/// The importances divide the cut sets' contributions by the cut sets' own
/// top, not by the ordered value, so no event exceeds 100% (#224).
#[test]
fn importances_stay_within_the_cut_sets() {
    let (tree, db) = pand("A, B", 0.1, 0.5);
    let r = probability_report(&tree, &db, &ProbabilityOptions::default()).unwrap();
    assert!((r.top - 0.022_571).abs() < 1e-6, "{}", r.top);
    for e in &r.events {
        assert!((e.contribution - 0.05).abs() < 1e-12, "{e:?}");
        assert!((e.importance_pct - 100.0).abs() < 1e-9, "{e:?}");
    }
}
