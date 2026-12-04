#![allow(clippy::unwrap_used, clippy::panic)]
//! Cut set generation stops with an error at `MAX_CUT_SETS` instead of using
//! all memory (#178).

use ftar_core::Error;
use ftar_core::analysis::{
    MAX_CUT_SETS, ProbabilityOptions, minimal_cut_sets, minimal_cut_sets_limited,
    probability_report,
};
use ftar_core::text::parse_text;
use ftar_core::{PrimaryEventDb, Tree};

/// `top` over `groups` ORs of `width` events each (`width^groups` cut sets for an AND).
fn gates_of_ors(top: &str, groups: usize, width: usize) -> (Tree, PrimaryEventDb) {
    let gates: Vec<String> = (0..groups).map(|i| format!("G{i}")).collect();
    let mut s = format!("Gate: TOP\n- type: {top}\n- inputs: {}\n", gates.join(", "));
    for g in &gates {
        let ids: Vec<String> = (0..width).map(|j| format!("{g}_{j}")).collect();
        s += &format!("\nGate: {g}\n- type: OR\n- inputs: {}\n", ids.join(", "));
    }
    for g in &gates {
        for j in 0..width {
            s += &format!(
                "\nEvent: {g}_{j}\n- model_type: Fixed\n- probability: 0.1\n- intensity: 0\n"
            );
        }
    }
    let d = parse_text(s.as_bytes()).unwrap();
    (d.tree, d.db)
}

fn is_too_large<T>(r: ftar_core::Result<T>) {
    match r {
        Err(Error::TooLarge(m)) => {
            assert!(m.contains(&MAX_CUT_SETS.to_string()), "{m}");
            assert!(m.contains("lower maximum cut set order"), "{m}");
        }
        // Not the value: printing 10^7 cut sets would bury the message.
        Err(e) => panic!("expected TooLarge, got {e}"),
        Ok(_) => panic!("expected TooLarge, got a result"),
    }
}

#[test]
fn an_and_of_ors_past_the_limit_is_an_error() {
    // 10^7 cut sets: used to take 1.4 GB; 10^8 would have needed about 14 GB.
    let (tree, db) = gates_of_ors("AND", 7, 10);
    is_too_large(minimal_cut_sets(&tree));
    is_too_large(probability_report(
        &tree,
        &db,
        &ProbabilityOptions::default(),
    ));
}

#[test]
fn an_order_limit_brings_it_back_under() {
    // Every cut set has order 7, so order 6 leaves none, without building them.
    let (tree, _) = gates_of_ors("AND", 7, 10);
    assert!(minimal_cut_sets_limited(&tree, 6).unwrap().is_empty());
}

#[test]
fn large_trees_within_the_limit_still_work() {
    // 2^14 = 16384 cut sets, the largest `andor` benchmark tree.
    let (tree, _) = gates_of_ors("AND", 14, 2);
    assert_eq!(minimal_cut_sets(&tree).unwrap().len(), 16_384);
}
