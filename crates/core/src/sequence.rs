//! PRIORITY-AND gates with their order: the gate occurs only when every input
//! has failed, from left to right (a single input occurs on its own).
//!
//! Order needs times. Each primary event fails at a random time with a
//! constant rate, chosen so that it has failed by the unit time `t` with its
//! probability `p`: `P(failed by s) = 1 - (1 - p)^(s/t)`. For an event given
//! by a failure rate this is its own exponential law; an event with `p = 1`
//! has failed from the start, and equal times count as in order. Events are
//! independent and do not get repaired.
//!
//! [`ordered_probability`] gives the probability that the top event holds at
//! `t`. A gate is computed from the distributions of its inputs' failure
//! times, so it needs inputs that are independent of each other and of the
//! rest of the tree:
//! * the inputs of a PRIORITY-AND share no primary event with each other or
//!   with anything outside the gate (each input is a module);
//! * no XOR inside a PRIORITY-AND (an exclusive OR can stop holding, so the
//!   time it holds since is not its first failure time).
//!
//! For two inputs with distributions `F1` and `F2` the gate's value is
//! `∫ F1(s) dF2(s)` over `[0, t]`, and each further input repeats the step
//! (`G_k(s) = ∫ G_{k-1}(u) dF_k(u)` over `[0, s]`). The integrals use the
//! trapezoid rule on [`STEPS`] steps; for exponential inputs the error is
//! below `1e-7` of the value. Monte Carlo ([`crate::montecarlo`]) draws the
//! same failure times and handles any tree.

use std::collections::HashMap;

use crate::boolean::Expr;
use crate::error::Result;

/// Time steps of the integration over `[0, t]`.
pub const STEPS: usize = 4096;

/// Most decision-diagram node evaluations [`ordered_probability`] does
/// before it gives up (about a second of work).
pub const MAX_WORK: usize = 200_000_000;

/// Why [`ordered_probability`] gave no value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unordered {
    /// A PRIORITY-AND's inputs share primary events, with each other or with
    /// the rest of the tree, or hold a XOR gate.
    Dependent,
    /// The calculation would take more than [`MAX_WORK`].
    TooLarge,
}

/// The probability that `expr` holds at the unit time, with PRIORITY-AND in
/// order and event `i` failed by then with `probs[i]`.
pub fn ordered_probability(
    expr: &Expr,
    probs: &[f64],
) -> Result<std::result::Result<f64, Unordered>> {
    let mut total = HashMap::new();
    count(expr, &mut total);
    if !modular(expr, &total) {
        return Ok(Err(Unordered::Dependent));
    }
    let mut cx = Cx {
        probs,
        work: 0,
        over: false,
    };
    let curve = cx.curve(expr, false)?;
    if cx.over {
        return Ok(Err(Unordered::TooLarge));
    }
    Ok(Ok(curve.last().copied().unwrap_or(0.0)))
}

/// Probability that an event of probability `p` at the unit time has failed
/// by `x` unit times (`0 <= x <= 1`).
fn by(p: f64, x: f64) -> f64 {
    if p >= 1.0 {
        1.0
    } else if p > 0.0 {
        // 1 - (1 - p)^x, accurate for small p
        -(x * (-p).ln_1p()).exp_m1()
    } else {
        0.0
    }
}

/// How often each event appears in `e`.
fn count(e: &Expr, out: &mut HashMap<usize, u32>) {
    match e {
        Expr::Event(i) => *out.entry(*i).or_insert(0) += 1,
        Expr::And(xs) | Expr::Or(xs) | Expr::ExactlyOne(xs) | Expr::InOrder(xs) => {
            for x in xs {
                count(x, out);
            }
        }
    }
}

fn has_exactly_one(e: &Expr) -> bool {
    match e {
        Expr::Event(_) => false,
        Expr::ExactlyOne(_) => true,
        Expr::And(xs) | Expr::Or(xs) | Expr::InOrder(xs) => xs.iter().any(has_exactly_one),
    }
}

/// Every input of every `InOrder` holds all appearances of its events, and
/// none holds a XOR.
fn modular(e: &Expr, total: &HashMap<usize, u32>) -> bool {
    match e {
        Expr::Event(_) => true,
        Expr::And(xs) | Expr::Or(xs) | Expr::ExactlyOne(xs) => xs.iter().all(|x| modular(x, total)),
        Expr::InOrder(xs) => xs.iter().all(|x| {
            let mut here = HashMap::new();
            count(x, &mut here);
            !has_exactly_one(x)
                && here.iter().all(|(i, n)| total.get(i) == Some(n))
                && modular(x, total)
        }),
    }
}

struct Cx<'a> {
    probs: &'a [f64],
    work: usize,
    over: bool,
}

impl Cx<'_> {
    /// `P(e holds at s)` for `s = j/STEPS` unit times, `j = 0..=STEPS`; only
    /// the last point unless `full`. For an `e` without XOR this is the
    /// distribution of its failure time.
    fn curve(&mut self, e: &Expr, full: bool) -> Result<Vec<f64>> {
        if self.over {
            return Ok(vec![0.0]);
        }
        match e {
            Expr::InOrder(xs) => {
                let Some((first, rest)) = xs.split_first() else {
                    return Ok(vec![0.0]);
                };
                let mut g = self.curve(first, true)?;
                for x in rest {
                    let f = self.curve(x, true)?;
                    g = chain(&g, &f);
                }
                Ok(g)
            }
            _ => {
                // Each outermost PRIORITY-AND becomes an extra event whose
                // probabilities come from its own curve.
                let n = self.probs.len();
                let mut gates = Vec::new();
                let outer = lift(e, n, &mut gates);
                let mut curves = Vec::with_capacity(gates.len());
                for g in &gates {
                    curves.push(self.curve(g, true)?);
                }
                let diagram = outer.diagram(n + gates.len())?;
                let points: Vec<usize> = if full {
                    (0..=STEPS).collect()
                } else {
                    vec![STEPS]
                };
                self.work = self
                    .work
                    .saturating_add(points.len().saturating_mul(diagram.size() + n));
                if self.work > MAX_WORK {
                    self.over = true;
                    return Ok(vec![0.0]);
                }
                let mut ps = vec![0.0; n + gates.len()];
                let mut out = Vec::with_capacity(points.len());
                for j in points {
                    let x = j as f64 / STEPS as f64;
                    for (q, &p) in ps.iter_mut().zip(self.probs) {
                        *q = by(p, x);
                    }
                    for (q, c) in ps.iter_mut().skip(n).zip(&curves) {
                        *q = c.get(j).copied().unwrap_or(0.0);
                    }
                    out.push(diagram.probability(&ps));
                }
                Ok(out)
            }
        }
    }
}

/// `e` with each outermost `InOrder` replaced by event `n + k`, the `k`-th
/// pushed onto `gates`.
fn lift(e: &Expr, n: usize, gates: &mut Vec<Expr>) -> Expr {
    match e {
        Expr::Event(i) => Expr::Event(*i),
        Expr::InOrder(_) => {
            gates.push(e.clone());
            Expr::Event(n + gates.len() - 1)
        }
        Expr::And(xs) => Expr::And(xs.iter().map(|x| lift(x, n, gates)).collect()),
        Expr::Or(xs) => Expr::Or(xs.iter().map(|x| lift(x, n, gates)).collect()),
        Expr::ExactlyOne(xs) => Expr::ExactlyOne(xs.iter().map(|x| lift(x, n, gates)).collect()),
    }
}

/// `H(s) = P(T1 <= T2 <= s)` from the distributions `G` of `T1` and `F` of
/// `T2` on the grid: `H(0) = G(0) F(0)` (both failed from the start), then
/// `dH = G dF` by the trapezoid rule.
fn chain(g: &[f64], f: &[f64]) -> Vec<f64> {
    let mut h = Vec::with_capacity(f.len());
    let mut acc = g.first().copied().unwrap_or(0.0) * f.first().copied().unwrap_or(0.0);
    h.push(acc);
    for (gw, fw) in g.windows(2).zip(f.windows(2)) {
        if let ([g0, g1], [f0, f1]) = (gw, fw) {
            acc += 0.5 * (g0 + g1) * (f1 - f0);
        }
        h.push(acc);
    }
    h
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn ev(i: usize) -> Expr {
        Expr::Event(i)
    }

    fn ordered(e: &Expr, probs: &[f64]) -> f64 {
        ordered_probability(e, probs).unwrap().unwrap()
    }

    /// P(T1 <= T2 <= 1) for exponential times with rates `l1`, `l2`.
    fn two(p1: f64, p2: f64) -> f64 {
        let (l1, l2) = (-(1.0 - p1).ln(), -(1.0 - p2).ln());
        l1 / (l1 + l2) * (1.0 - (-(l1 + l2)).exp()) - (-l2).exp() * (1.0 - (-l1).exp())
    }

    #[test]
    fn two_inputs_match_the_closed_form_and_split_the_and() {
        let a_first = ordered(&Expr::InOrder(vec![ev(0), ev(1)]), &[0.1, 0.5]);
        let b_first = ordered(&Expr::InOrder(vec![ev(1), ev(0)]), &[0.1, 0.5]);
        assert!(
            (a_first - two(0.1, 0.5)).abs() < 1e-7 * a_first,
            "{a_first}"
        );
        assert!((a_first - 0.022_571).abs() < 1e-6, "{a_first}");
        assert!(
            (b_first - two(0.5, 0.1)).abs() < 1e-7 * b_first,
            "{b_first}"
        );
        // Both orders together are the AND.
        assert!(
            (a_first + b_first - 0.05).abs() < 1e-9,
            "{}",
            a_first + b_first
        );
    }

    #[test]
    fn equal_events_give_one_order_in_n_factorial() {
        let e = Expr::InOrder(vec![ev(0), ev(1), ev(2)]);
        let p = ordered(&e, &[0.3, 0.3, 0.3]);
        assert!((p - 0.3f64.powi(3) / 6.0).abs() < 1e-7 * p, "{p}");
    }

    #[test]
    fn certain_and_impossible_inputs() {
        let e = Expr::InOrder(vec![ev(0), ev(1)]);
        // A failed from the start: the order always holds.
        assert!((ordered(&e, &[1.0, 0.4]) - 0.4).abs() < 1e-12);
        // B failed from the start: only if A did too.
        assert_eq!(ordered(&e, &[0.4, 1.0]), 0.0);
        assert_eq!(ordered(&e, &[1.0, 1.0]), 1.0);
        assert_eq!(ordered(&e, &[0.0, 0.5]), 0.0);
        assert!((ordered(&Expr::InOrder(vec![ev(0)]), &[0.25]) - 0.25).abs() < 1e-15);
    }

    #[test]
    fn an_input_gate_uses_its_failure_time() {
        // PAND(A or B, C): P(min(Ta, Tb) <= Tc <= 1) = PAND of one event
        // with A's and B's rates added.
        let e = Expr::InOrder(vec![Expr::Or(vec![ev(0), ev(1)]), ev(2)]);
        let p = ordered(&e, &[0.1, 0.2, 0.3]);
        let want = two(1.0 - 0.9 * 0.8, 0.3);
        assert!((p - want).abs() < 1e-7 * want, "{p} {want}");
    }

    #[test]
    fn a_gate_inside_the_tree_is_an_independent_event() {
        // C or PAND(A, B)
        let e = Expr::Or(vec![ev(2), Expr::InOrder(vec![ev(0), ev(1)])]);
        let p = ordered(&e, &[0.1, 0.5, 0.2]);
        let g = two(0.1, 0.5);
        assert!((p - (0.2 + g - 0.2 * g)).abs() < 1e-8, "{p}");
    }

    #[test]
    fn shared_events_and_xor_inputs_are_refused() {
        let shared = Expr::InOrder(vec![ev(0), Expr::Or(vec![ev(0), ev(1)])]);
        assert_eq!(
            ordered_probability(&shared, &[0.1, 0.2]).unwrap(),
            Err(Unordered::Dependent)
        );
        let outside = Expr::And(vec![ev(0), Expr::InOrder(vec![ev(0), ev(1)])]);
        assert_eq!(
            ordered_probability(&outside, &[0.1, 0.2]).unwrap(),
            Err(Unordered::Dependent)
        );
        let xor = Expr::InOrder(vec![Expr::ExactlyOne(vec![ev(0), ev(1)]), ev(2)]);
        assert_eq!(
            ordered_probability(&xor, &[0.1, 0.2, 0.3]).unwrap(),
            Err(Unordered::Dependent)
        );
        // An event used twice inside one input is fine.
        let inside = Expr::InOrder(vec![
            Expr::Or(vec![ev(0), Expr::And(vec![ev(0), ev(1)])]),
            ev(2),
        ]);
        assert!(
            ordered_probability(&inside, &[0.1, 0.2, 0.3])
                .unwrap()
                .is_ok()
        );
    }

    #[test]
    fn small_probabilities_keep_their_precision() {
        let p = ordered(&Expr::InOrder(vec![ev(0), ev(1)]), &[1e-9, 1e-9]);
        assert!((p / 0.5e-18 - 1.0).abs() < 1e-6, "{p}");
    }
}
