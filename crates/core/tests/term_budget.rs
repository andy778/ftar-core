#![allow(clippy::unwrap_used)]
//! The inclusion-exclusion expansion stops at a work budget instead of running
//! for hours (#175), and the partial sums it keeps still bound the answer.

use ftar_core::analysis::{MAX_COMBINATIONS, ProbabilityOptions, TermsStopped, probability_report};
use ftar_core::report::probability_report_text;
use ftar_core::text::parse_text;
use ftar_core::{PrimaryEventDb, Tree};

/// An OR of `n` independent events, each with probability `p`: `n` cut sets of order 1.
fn or_of(n: usize, p: f64) -> (Tree, PrimaryEventDb) {
    let ids: Vec<String> = (0..n).map(|i| format!("E{i}")).collect();
    let mut s = format!("Gate: TOP\n- type: OR\n- inputs: {}\n", ids.join(", "));
    for id in &ids {
        s += &format!("\nEvent: {id}\n- model_type: Fixed\n- probability: {p}\n- intensity: 0\n");
    }
    let d = parse_text(s.as_bytes()).unwrap();
    (d.tree, d.db)
}

#[test]
fn forty_cut_sets_stop_at_the_budget_with_valid_bounds() {
    let (tree, db) = or_of(40, 0.01);
    let r = probability_report(&tree, &db, &ProbabilityOptions::default()).unwrap();
    let stop = r.stopped.unwrap();
    // C(40, 1..=7) sum to under the budget; C(40, 8) = 76,904,685 takes it over.
    assert_eq!(stop.term, 8);
    assert_eq!(stop.combinations, 76_904_685);
    assert_eq!(r.terms.len(), 7);
    assert!(!r.exact);

    let truth = 1.0 - 0.99f64.powi(40);
    let (lower, upper) = (r.partial_sums[5], r.partial_sums[6]);
    assert!(
        lower <= truth && truth <= upper,
        "{lower} <= {truth} <= {upper}"
    );
    assert!(stop.message().contains("the last two partial sums bound"));
}

#[test]
fn a_stop_after_one_term_gives_only_an_upper_bound() {
    // C(n, 2) passes the budget from n = 14,143 on; say so without building that tree.
    let stop = TermsStopped {
        term: 2,
        combinations: MAX_COMBINATIONS + 1,
    };
    let m = stop.message();
    assert!(m.starts_with("Stopped after 1 term: term 2"), "{m}");
    assert!(m.contains("is an upper bound"), "{m}");
}

#[test]
fn small_trees_are_exact_as_before() {
    // 16 cut sets and the default 16 terms: everything OpenFTA computes.
    let (tree, db) = or_of(16, 0.1);
    let r = probability_report(&tree, &db, &ProbabilityOptions::default()).unwrap();
    assert_eq!(r.stopped, None);
    assert!(r.exact);
    assert_eq!(r.terms.len(), 16);
    assert!((r.top - (1.0 - 0.9f64.powi(16))).abs() < 1e-12);
}

#[test]
fn asking_for_fewer_terms_is_not_a_stop() {
    let (tree, db) = or_of(40, 0.01);
    let opts = ProbabilityOptions {
        terms: 3,
        ..Default::default()
    };
    let r = probability_report(&tree, &db, &opts).unwrap();
    assert_eq!(r.stopped, None);
    assert_eq!(r.terms.len(), 3);
}

#[test]
fn the_report_says_where_it_stopped() {
    let (tree, db) = or_of(40, 0.01);
    let opts = ProbabilityOptions::default();
    let r = probability_report(&tree, &db, &opts).unwrap();
    let events = tree.primary_event_ids();
    let text = probability_report_text("or40", "t", &events, 1, &opts, &r);
    assert!(text.contains("Stopped after 7 terms: term 8"), "{text}");
    assert!(!text.contains("Exact value"));

    let (tree, db) = or_of(3, 0.1);
    let r = probability_report(&tree, &db, &opts).unwrap();
    let text = probability_report_text("or3", "t", &tree.primary_event_ids(), 1, &opts, &r);
    assert!(!text.contains("Stopped"), "{text}");
}
