#![allow(clippy::unwrap_used)]
//! XOR gates are analysed as a true exclusive OR: exactly one input occurs
//! (#201). OpenFTA reads XOR as OR, and so do the cut sets; the result says so
//! (#177, #185).

use ftar_core::analysis::{
    ProbabilityOptions, XOR_EXCLUSIVE, XOR_EXCLUSIVE_MC, probability_report,
};
use ftar_core::montecarlo::{Method, MonteCarloOptions, simulate};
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

fn gate_of_two(kind: &str, pa: f64, pb: f64) -> (Tree, PrimaryEventDb) {
    parse(&format!(
        "Gate: TOP\n- type: {kind}\n- inputs: A, B\n{}{}",
        event("A", pa),
        event("B", pb)
    ))
}

fn top(tree: &Tree, db: &PrimaryEventDb) -> f64 {
    let r = probability_report(tree, db, &ProbabilityOptions::default()).unwrap();
    assert!(r.exact);
    r.top
}

#[test]
fn a_xor_of_two_certain_events_never_occurs() {
    // The tester's example: both inputs at 1, so both always occur and the
    // exclusive OR never does. OpenFTA says 1.
    let (tree, db) = gate_of_two("XOR", 1.0, 1.0);
    let r = probability_report(&tree, &db, &ProbabilityOptions::default()).unwrap();
    assert_eq!(r.top, 0.0);
    assert!(r.exact && r.xor_exclusive);
    // The cut sets and terms still read XOR as OR.
    assert_eq!(r.cut_sets.len(), 2);
    assert_eq!(r.partial_sums.last().copied(), Some(1.0));
    let opts = ProbabilityOptions::default();
    let text = probability_report_text("xor", "t", &tree.primary_event_ids(), 1, &opts, &r);
    assert!(text.contains("Exact value : 0.000000E+00"), "{text}");
    assert!(text.contains(XOR_EXCLUSIVE), "{text}");
}

#[test]
fn a_xor_is_p_a_plus_p_b_minus_twice_both() {
    let (tree, db) = gate_of_two("XOR", 0.5, 0.5);
    assert!((top(&tree, &db) - 0.5).abs() < 1e-15);
    let (tree, db) = gate_of_two("XOR", 0.1, 0.2);
    assert!((top(&tree, &db) - (0.1 + 0.2 - 2.0 * 0.1 * 0.2)).abs() < 1e-15);
    // Rare events: close to the OR value.
    let (tree, db) = gate_of_two("XOR", 1e-3, 1e-3);
    let (or_tree, or_db) = gate_of_two("OR", 1e-3, 1e-3);
    let (x, o) = (top(&tree, &db), top(&or_tree, &or_db));
    assert!((o - x - 1e-6).abs() < 1e-15, "{x} {o}");
}

#[test]
fn a_xor_below_the_top_and_events_shared_between_its_inputs() {
    // TOP = C and (G1 xor G2), G1 = A or B, G2 = B and D. B is in both inputs.
    let s = format!(
        "Gate: TOP\n- type: AND\n- inputs: X, C\n\
         \nGate: X\n- type: XOR\n- inputs: G1, G2\n\
         \nGate: G1\n- type: OR\n- inputs: A, B\n\
         \nGate: G2\n- type: AND\n- inputs: B, D\n{}{}{}{}",
        event("A", 0.3),
        event("B", 0.4),
        event("C", 0.5),
        event("D", 0.6)
    );
    let (tree, db) = parse(&s);
    let p = [0.3, 0.4, 0.5, 0.6];
    let mut want = 0.0;
    for bits in 0..16u32 {
        let f: Vec<bool> = (0..4).map(|i| bits >> i & 1 == 1).collect();
        let (g1, g2) = (f[0] || f[1], f[1] && f[3]);
        if f[2] && (g1 != g2) {
            want += (0..4)
                .map(|i| if f[i] { p[i] } else { 1.0 - p[i] })
                .product::<f64>();
        }
    }
    let r = probability_report(&tree, &db, &ProbabilityOptions::default()).unwrap();
    assert!(r.xor_exclusive);
    assert!((r.top - want).abs() < 1e-15, "{} != {want}", r.top);
}

#[test]
fn trees_without_a_xor_are_unchanged_and_carry_no_note() {
    let (tree, db) = gate_of_two("OR", 0.5, 0.5);
    let r = probability_report(&tree, &db, &ProbabilityOptions::default()).unwrap();
    assert!(!r.xor_exclusive);
    assert!((r.top - 0.75).abs() < 1e-15);
    let opts = ProbabilityOptions::default();
    let text = probability_report_text("or", "t", &tree.primary_event_ids(), 1, &opts, &r);
    assert!(!text.contains(XOR_EXCLUSIVE), "{text}");
}

#[test]
fn monte_carlo_simulates_a_xor_as_exclusive_or() {
    for method in [Method::FirstFailure, Method::Direct] {
        let opts = MonteCarloOptions {
            trials: 20_000,
            method,
            ..Default::default()
        };
        let (tree, db) = gate_of_two("XOR", 0.5, 0.5);
        let r = simulate(&tree, &db, &opts).unwrap();
        assert!((r.probability - 0.5).abs() < 0.03, "{}", r.probability);
        assert!(r.xor_exclusive);
        let text = monte_carlo_report_text("xor", "t", 1.0, &r, &failure_statistics_from_modes(&r));
        assert!(text.contains(XOR_EXCLUSIVE_MC), "{text}");

        let (tree, db) = gate_of_two("XOR", 1.0, 1.0);
        assert_eq!(simulate(&tree, &db, &opts).unwrap().system_failures, 0);

        let (tree, db) = gate_of_two("OR", 0.5, 0.5);
        let r = simulate(&tree, &db, &opts).unwrap();
        assert!((r.probability - 0.75).abs() < 0.03, "{}", r.probability);
        assert!(!r.xor_exclusive);
        let text = monte_carlo_report_text("or", "t", 1.0, &r, &failure_statistics_from_modes(&r));
        assert!(!text.contains(XOR_EXCLUSIVE_MC), "{text}");
    }
}

/// The importances read XOR as OR, like the cut sets they come from:
/// 0.5 / 0.75, not 0.5 / 0.5 (#224).
#[test]
fn importances_read_xor_as_or() {
    let (tree, db) = gate_of_two("XOR", 0.5, 0.5);
    let r = probability_report(&tree, &db, &ProbabilityOptions::default()).unwrap();
    assert!((r.top - 0.5).abs() < 1e-12);
    for e in &r.events {
        assert!((e.importance_pct - 200.0 / 3.0).abs() < 1e-9, "{e:?}");
    }
}
