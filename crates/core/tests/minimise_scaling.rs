#![allow(clippy::unwrap_used)]
//! Minimising cut sets of mixed orders from unrelated branches does not
//! compare every pair (#180): 181,125 cut sets took 18 s, now well under one.

use ftar_core::analysis::minimal_cut_sets;
use ftar_core::text::parse_text;

#[test]
fn unrelated_branches_of_different_orders_minimise_quickly() {
    // OR of (AND of 2 ORs of 300) and (AND of 3 ORs of 45): 90,000 cut sets of
    // order 2 and 91,125 of order 3, no event shared.
    let mut s = String::from("Gate: TOP\n- type: OR\n- inputs: A, B\n");
    let mut events = Vec::new();
    for (name, groups, width) in [("A", 2, 300), ("B", 3, 45)] {
        let gates: Vec<String> = (0..groups).map(|i| format!("{name}{i}")).collect();
        s += &format!(
            "\nGate: {name}\n- type: AND\n- inputs: {}\n",
            gates.join(", ")
        );
        for g in &gates {
            let ids: Vec<String> = (0..width).map(|j| format!("{g}_{j}")).collect();
            s += &format!("\nGate: {g}\n- type: OR\n- inputs: {}\n", ids.join(", "));
            events.extend(ids);
        }
    }
    for e in &events {
        s += &format!("\nEvent: {e}\n- model_type: Fixed\n- probability: 0.1\n- intensity: 0\n");
    }
    let d = parse_text(s.as_bytes()).unwrap();
    let start = std::time::Instant::now();
    let sets = minimal_cut_sets(&d.tree).unwrap();
    assert_eq!(sets.len(), 90_000 + 91_125);
    // Generous for a debug build on a slow runner; the old code took minutes here.
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}
