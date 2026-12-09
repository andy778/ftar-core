//! Monte Carlo simulation of the top event, after OpenFTA's
//! `generate_monte_carlo_simulation`.
//!
//! The default [`Method::FirstFailure`] is OpenFTA's "fast" method: only runs
//! with at least one component failure are simulated. The *first* failed event
//! (first in list order, not in time) is drawn from its exact conditional
//! distribution and every later event fails independently with its own
//! probability. The estimate is then `P(any failure) * failures / tests`, which
//! is unbiased and far less noisy than drawing every event when failures are
//! rare. [`Method::Direct`] is OpenFTA's `SLOW` variant: every event is drawn on
//! every trial.
//!
//! The system fails when every event of some minimal cut set has failed; in a
//! tree with a XOR gate, when its top event occurs with XOR as exclusive OR
//! (#201), as cut sets read XOR as OR. In a tree with a PRIORITY-AND gate
//! each failed event also gets a failure time (see [`crate::sequence`]) and
//! the gate occurs only when its inputs failed from left to right; the draw
//! that decides a failure also gives its time, so the random stream of a tree
//! without one is unchanged. Every
//! distinct failure vector is recorded with its count (OpenFTA keeps them all:
//! `MONTE_MAX_F` is 0 = unlimited). The PRNG is built in, so results are
//! reproducible per seed (they cannot match the C `rand()` stream).

use std::collections::HashMap;

use crate::analysis::{CutSet, minimal_cut_sets};
use crate::error::{Error, Result};
use crate::model::{EventType, PrimaryEventDb, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Method {
    /// OpenFTA's default: simulate only runs with at least one failure.
    #[default]
    FirstFailure,
    /// Draw every event on every trial (OpenFTA's `SLOW`).
    Direct,
}

#[derive(Debug, Clone)]
pub struct MonteCarloOptions {
    pub trials: u64,
    pub unit_time: f64,
    pub seed: u64,
    pub method: Method,
}

impl Default for MonteCarloOptions {
    fn default() -> Self {
        Self {
            trials: 100_000,
            unit_time: 1.0,
            seed: 0x9E37_79B9_7F4A_7C15,
            method: Method::FirstFailure,
        }
    }
}

impl MonteCarloReport {
    /// When no simulated run failed, `std_error` is 0 and says nothing; this
    /// is the one-sided 95% upper bound on the top-event probability instead
    /// (about `3 / trials`, scaled by `bas_prob`). `None` once failures were seen.
    pub fn upper_bound_95(&self) -> Option<f64> {
        (self.system_failures == 0).then(|| {
            let n = self.trials.max(1) as f64;
            self.bas_prob * (1.0 - 0.05f64.powf(1.0 / n))
        })
    }
}

#[derive(Debug, Clone)]
pub struct MonteCarloReport {
    pub method: Method,
    pub trials: u64,
    /// Simulated runs in which the top event occurred.
    pub system_failures: u64,
    /// Estimated probability of the top event: `bas_prob * failures / trials`.
    pub probability: f64,
    /// One standard error, as OpenFTA prints it: `probability / sqrt(failures)`.
    pub std_error: f64,
    /// Exact probability that at least one component fails.
    pub any_component_failure: f64,
    /// Factor applied to raw counts: `any_component_failure` for the
    /// first-failure method, `1.0` for the direct method.
    pub bas_prob: f64,
    /// For each primary event: number of *simulated* system failures in which it had failed.
    pub event_failures: Vec<(String, u64)>,
    /// In how many simulated runs each minimal cut set was fully failed.
    pub cut_set_hits: Vec<(CutSet, u64)>,
    /// Every distinct failure vector that caused a system failure, with its
    /// count, most frequent first (ties in lexicographic order).
    pub modes: Vec<(CutSet, u64)>,
    /// True when the tree has a XOR gate, which was simulated as exclusive
    /// OR (see [`crate::analysis::XOR_EXCLUSIVE_MC`]). `cut_set_hits` still
    /// read XOR as OR.
    pub xor_exclusive: bool,
    /// True when the tree has a PRIORITY-AND gate, which was simulated in
    /// order (see [`crate::analysis::PRIORITY_AND_ORDERED_MC`]).
    /// `cut_set_hits` still read it as AND.
    pub priority_and_ordered: bool,
}

struct Rng(u64);
impl Rng {
    /// Scramble the seed (splitmix64) so that neighbouring seeds give unrelated
    /// streams; the xorshift state must be non-zero.
    fn seeded(seed: u64) -> Self {
        let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        Rng(if z == 0 { 0x9E37_79B9_7F4A_7C15 } else { z })
    }
    fn next_f64(&mut self) -> f64 {
        // xorshift64*
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// Failure time, in unit times, of an event with probability `p` at the unit
/// time, from the draw `u < p` that failed it: given failure, `u` is uniform
/// on `[0, p)`, and `ln(1 - u) / ln(1 - p)` has the event's exponential law
/// on `[0, 1]`. A certain event has failed from the start.
fn failure_time(u: f64, p: f64) -> f64 {
    if p < 1.0 {
        ((-u).ln_1p() / (-p).ln_1p()).max(0.0)
    } else {
        0.0
    }
}

/// One trial's failures, and their times when `times` is not empty. With
/// `first` (OpenFTA's `rand_disc`), the first failure is picked from those
/// weights and only later events are drawn.
fn draw(
    rng: &mut Rng,
    probs: &[f64],
    first: Option<&[f64]>,
    failed: &mut [bool],
    times: &mut [f64],
) {
    let ordered = !times.is_empty();
    let mut start = 0;
    if let Some(rel) = first {
        let u = rng.next_f64();
        let mut acc = 0.0;
        let mut pick = rel.len().saturating_sub(1);
        for (i, r) in rel.iter().enumerate() {
            acc += r;
            if u < acc {
                pick = i;
                break;
            }
        }
        failed[pick] = true;
        if ordered {
            // An extra draw for its time: only in trees with a PRIORITY-AND.
            times[pick] = failure_time(rng.next_f64() * probs[pick], probs[pick]);
        }
        start = pick + 1;
    }
    for j in start..failed.len() {
        let u = rng.next_f64();
        failed[j] = u < probs[j];
        if ordered && failed[j] {
            times[j] = failure_time(u, probs[j]);
        }
    }
}

/// OpenFTA's `calc_bas_parms`: P(event i is the first failure | any failure)
/// for each event, and P(at least one failure).
fn first_failure_weights(probs: &[f64]) -> (Vec<f64>, f64) {
    let mut p0 = 1.0f64;
    let mut rel: Vec<f64> = Vec::with_capacity(probs.len());
    for p in probs {
        rel.push(p0 * p);
        p0 *= 1.0 - p;
    }
    let any = 1.0 - p0;
    if any > 0.0 {
        for r in &mut rel {
            *r /= any;
        }
    }
    (rel, any)
}

pub fn simulate(
    tree: &Tree,
    db: &PrimaryEventDb,
    opts: &MonteCarloOptions,
) -> Result<MonteCarloReport> {
    crate::model::check_unit_time(opts.unit_time)?;
    let sets = minimal_cut_sets(tree)?;
    let ids = tree.primary_event_ids();
    let probs: Vec<f64> = ids
        .iter()
        .map(|id| {
            db.effective_probability(id, opts.unit_time)
                .ok_or_else(|| Error::MissingEvent(id.clone()))
        })
        .collect::<Result<_>>()?;
    let indexed: Vec<Vec<usize>> = sets
        .iter()
        .map(|s| {
            s.iter()
                .filter_map(|id| ids.iter().position(|x| x.as_str() == id))
                .collect()
        })
        .collect();

    // Cut sets read XOR as OR and PRIORITY-AND as AND: a tree with either is
    // evaluated as a whole.
    let xor_exclusive = tree.has(EventType::Xor);
    let ordered = tree.has(EventType::PriorityAnd);
    let exclusive = if xor_exclusive || ordered {
        Some(crate::boolean::Expr::compile(tree, &ids)?)
    } else {
        None
    };

    let (rel, any) = first_failure_weights(&probs);
    let first_failure = opts.method == Method::FirstFailure;
    let bas_prob = if first_failure { any } else { 1.0 };

    let mut rng = Rng::seeded(opts.seed);
    let mut failed = vec![false; ids.len()];
    let mut times = vec![f64::INFINITY; if ordered { ids.len() } else { 0 }];
    let mut event_failures = vec![0u64; ids.len()];
    let mut hits = vec![0u64; sets.len()];
    let mut modes: HashMap<Vec<usize>, u64> = HashMap::new();
    let mut system_failures = 0u64;

    // All primary event probabilities zero: nothing can fail, so run no trials. OpenFTA still
    // runs them (failing the last event) and only then reports the analysis abandoned
    // (docs/VERIFICATION.md item 21).
    let runnable = any > 0.0;
    for _ in 0..if runnable { opts.trials } else { 0 } {
        failed.fill(false);
        times.fill(f64::INFINITY);
        let first = first_failure.then_some(rel.as_slice());
        draw(&mut rng, probs.as_slice(), first, &mut failed, &mut times);
        let mut top = false;
        for (h, cs) in hits.iter_mut().zip(&indexed) {
            if cs.iter().all(|&e| failed[e]) {
                *h += 1;
                top = true;
            }
        }
        if let Some(e) = &exclusive {
            top = e.as_ref().is_some_and(|e| {
                if ordered {
                    e.since(&times).is_finite()
                } else {
                    e.holds(&failed)
                }
            });
        }
        if top {
            system_failures += 1;
            for (c, f) in event_failures.iter_mut().zip(&failed) {
                *c += u64::from(*f);
            }
            let vec: Vec<usize> = (0..failed.len()).filter(|&i| failed[i]).collect();
            *modes.entry(vec).or_insert(0) += 1;
        }
    }

    let n = opts.trials.max(1) as f64;
    let probability = bas_prob * system_failures as f64 / n;
    let std_error = if system_failures > 0 {
        probability / (system_failures as f64).sqrt()
    } else {
        0.0
    };
    let mut modes: Vec<(CutSet, u64)> = modes
        .into_iter()
        .map(|(v, c)| (v.into_iter().map(|i| ids[i].clone()).collect(), c))
        .collect();
    modes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Ok(MonteCarloReport {
        method: opts.method,
        trials: opts.trials,
        system_failures,
        probability,
        std_error,
        any_component_failure: any,
        bas_prob,
        event_failures: ids.into_iter().zip(event_failures).collect(),
        cut_set_hits: sets.into_iter().zip(hits).collect(),
        modes,
        xor_exclusive,
        priority_and_ordered: ordered,
    })
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::{failure_time, first_failure_weights};

    #[test]
    fn failure_times_follow_the_events_law() {
        // P(T <= x | failed) = (1 - (1 - p)^x) / p: the median of u in [0, p).
        let p = 0.5;
        let x = failure_time(0.25, p);
        assert!(((1.0 - (1.0 - p).powf(x)) / p - 0.5).abs() < 1e-12, "{x}");
        assert_eq!(failure_time(0.0, p), 0.0);
        assert!((failure_time(0.5 - 1e-12, p) - 1.0).abs() < 1e-9);
        assert_eq!(failure_time(0.3, 1.0), 0.0);
    }

    #[test]
    fn first_failure_weights_sum_to_one_given_any_failure() {
        let (rel, any) = first_failure_weights(&[0.5, 0.5]);
        assert_eq!(any, 0.75);
        // P(first is A | any) = 0.5 / 0.75, P(first is B | any) = 0.25 / 0.75.
        assert_eq!(rel, vec![0.5 / 0.75, 0.25 / 0.75]);
    }

    #[test]
    fn first_failure_weights_stay_zero_when_nothing_can_fail() {
        let (rel, any) = first_failure_weights(&[0.0, 0.0]);
        assert_eq!(any, 0.0);
        assert_eq!(rel, vec![0.0, 0.0]);
    }
}
