#![allow(clippy::unwrap_used)]
//! A probability analysis whose order limit left out cut sets says so (#176):
//! OpenFTA's numbers, "Exact value" included, stay as they are.

use std::path::Path;

use ftar_core::analysis::{
    ProbabilityOptions, minimal_cut_sets_up_to, order_limit_note, probability_report,
};
use ftar_core::project::Project;
use ftar_core::report::probability_report_text;

fn sump() -> Project {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/examples/sump-from-code.ftt");
    Project::load(file).unwrap()
}

fn at_order(p: &Project, max_order: usize) -> ftar_core::analysis::ProbabilityReport {
    let opts = ProbabilityOptions {
        max_order,
        ..Default::default()
    };
    probability_report(&p.tree, &p.db, &opts).unwrap()
}

#[test]
fn order_one_on_a_tree_with_order_two_cut_sets_is_marked() {
    let p = sump();
    let r = at_order(&p, 1);
    // OpenFTA's numbers: exact over the 4 cut sets of order 1.
    assert!(r.exact);
    assert_eq!(r.cut_sets.len(), 4);
    assert!((r.top - 0.036_581_698).abs() < 1e-9, "{}", r.top);
    assert_eq!(r.order_limited, Some(1));
    // And below the whole tree's value, as the note says.
    assert!(r.top < at_order(&p, usize::MAX).top);
}

#[test]
fn a_limit_that_leaves_nothing_out_is_not_marked() {
    let p = sump();
    // The largest cut set has order 2.
    assert_eq!(at_order(&p, 2).order_limited, None);
    assert_eq!(at_order(&p, usize::MAX).order_limited, None);
    assert!(!minimal_cut_sets_up_to(&p.tree, 2).unwrap().order_limited);
    assert!(minimal_cut_sets_up_to(&p.tree, 1).unwrap().order_limited);
}

#[test]
fn the_report_carries_the_note_only_when_marked() {
    let p = sump();
    let events = p.tree.primary_event_ids();
    let text = |order: usize| {
        let opts = ProbabilityOptions {
            max_order: order,
            ..Default::default()
        };
        let r = probability_report(&p.tree, &p.db, &opts).unwrap();
        probability_report_text("sump", "t", &events, order, &opts, &r)
    };
    let limited = text(1);
    assert!(limited.contains("Exact value"), "{limited}");
    assert!(limited.contains(&order_limit_note(1)), "{limited}");
    assert!(order_limit_note(1).contains("lower bound"));
    assert!(!text(2).contains("order limit"));
}
