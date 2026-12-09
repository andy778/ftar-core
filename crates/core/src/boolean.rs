//! The tree as a Boolean function, with XOR as a true exclusive OR (#201).
//!
//! Cut sets have no negation, so they read a XOR as OR, as OpenFTA does. A
//! tree with a XOR gate is therefore also compiled into an [`Expr`]: Monte
//! Carlo evaluates it on each run, and [`Expr::probability`] gives the exact
//! top-event probability through a binary decision diagram (BDD), which
//! handles events shared between the inputs of a XOR.
//!
//! Gate semantics follow the cut-set engine (`analysis::eval`), except XOR:
//! * AND / INHIBIT → all inputs; PRIORITY-AND → all inputs, and
//!   [`Expr::InOrder`] keeps their order for [`Expr::since`] and
//!   [`crate::sequence`] (the static functions read it as AND);
//! * OR / intermediate → any input; XOR → exactly one input;
//! * an analysed condition as first child of an OR/XOR is ANDed with the
//!   result, a not-analysed one is ignored; so are transfer-out events;
//! * an empty gate is ignored by its parent, and an empty top never occurs.

use std::collections::HashMap;

use crate::error::{Error, Result};
use crate::model::{EventType, Node, Tree};

/// Most BDD nodes [`Expr::probability`] builds before giving up.
pub const MAX_BDD_NODES: usize = 4_000_000;

/// A gate or event of the tree, events as indices into the caller's list.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Event(usize),
    And(Vec<Expr>),
    Or(Vec<Expr>),
    /// True when exactly one input is.
    ExactlyOne(Vec<Expr>),
    /// PRIORITY-AND: every input, failing from left to right. [`Expr::holds`]
    /// and [`Expr::probability`] know no times and read it as AND.
    InOrder(Vec<Expr>),
}

impl Expr {
    /// Compile `tree`, with each primary event (and analysed condition) as
    /// its index in `ids`. `None` when the top event can never occur.
    pub fn compile(tree: &Tree, ids: &[String]) -> Result<Option<Self>> {
        let pos: HashMap<&str, usize> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        compile(&tree.root, &pos)
    }

    /// True when the expression holds for these event states.
    pub fn holds(&self, failed: &[bool]) -> bool {
        match self {
            Expr::Event(i) => failed.get(*i).copied().unwrap_or(false),
            Expr::And(xs) | Expr::InOrder(xs) => xs.iter().all(|x| x.holds(failed)),
            Expr::Or(xs) => xs.iter().any(|x| x.holds(failed)),
            Expr::ExactlyOne(xs) => {
                let mut seen = false;
                for x in xs {
                    if x.holds(failed) {
                        if seen {
                            return false;
                        }
                        seen = true;
                    }
                }
                seen
            }
        }
    }

    /// Exact probability that the expression holds, with independent events
    /// failing with `probs[i]`.
    pub fn probability(&self, probs: &[f64]) -> Result<f64> {
        let d = self.diagram(probs.len())?;
        Ok(d.probability(probs))
    }

    /// The decision diagram of the expression over `events` events, to
    /// evaluate for many sets of probabilities.
    pub(crate) fn diagram(&self, events: usize) -> Result<Diagram> {
        let mut bdd = Bdd::new(order(self, events));
        let root = bdd.build(self)?;
        Ok(Diagram { bdd, root })
    }

    /// With each event failed at `times[i]` (infinite: not failed), the time
    /// since which the expression has held without a break; infinite when it
    /// does not hold. Only the order of the times matters. An `InOrder` holds
    /// when every input does and their times do not decrease from left to
    /// right (equal times count as in order); it holds since its last input.
    pub fn since(&self, times: &[f64]) -> f64 {
        match self {
            Expr::Event(i) => times.get(*i).copied().unwrap_or(f64::INFINITY),
            Expr::And(xs) => xs.iter().map(|x| x.since(times)).fold(0.0, f64::max),
            Expr::Or(xs) => xs
                .iter()
                .map(|x| x.since(times))
                .fold(f64::INFINITY, f64::min),
            Expr::ExactlyOne(xs) => {
                let mut one = f64::INFINITY;
                for t in xs.iter().map(|x| x.since(times)) {
                    if t.is_finite() {
                        if one.is_finite() {
                            return f64::INFINITY;
                        }
                        one = t;
                    }
                }
                one
            }
            Expr::InOrder(xs) => {
                let mut last = 0.0f64;
                for t in xs.iter().map(|x| x.since(times)) {
                    // An input that has not failed has an infinite time.
                    if !t.is_finite() || t < last {
                        return f64::INFINITY;
                    }
                    last = t;
                }
                last
            }
        }
    }
}

/// A compiled [`Expr`]: its probability for any event probabilities.
pub(crate) struct Diagram {
    bdd: Bdd,
    root: u32,
}

impl Diagram {
    pub(crate) fn probability(&self, probs: &[f64]) -> f64 {
        self.bdd.probability(self.root, probs)
    }

    /// Decision diagram nodes, a measure of the work of one evaluation.
    pub(crate) fn size(&self) -> usize {
        self.bdd.nodes.len()
    }
}

fn compile(n: &Node, pos: &HashMap<&str, usize>) -> Result<Option<Expr>> {
    use EventType::*;
    match n.kind {
        Basic | Undeveloped | External | Dormant | ConditionAnalysed => pos
            .get(n.id.as_str())
            .map(|&i| Some(Expr::Event(i)))
            .ok_or_else(|| Error::Parse(format!("primary event `{}` has no index", n.id))),
        ConditionNotAnalysed | TransferOut => Ok(None),
        TransferIn => Err(Error::Unsupported(format!(
            "transfer-in `{}` is not inlined; analyse the tree with its transfers loaded",
            n.id
        ))),
        Unknown => Err(Error::Parse("event of unknown type".into())),
        Or | Xor | Intermediate => {
            let mut kids = n.children.iter().peekable();
            let mut cond = None;
            if let Some(c) = kids.next_if(|c| c.kind == ConditionAnalysed) {
                cond = compile(c, pos)?;
            }
            kids.next_if(|c| c.kind == ConditionNotAnalysed);
            let mut xs = Vec::new();
            for c in kids {
                xs.extend(compile(c, pos)?);
            }
            let body = (!xs.is_empty()).then(|| {
                if n.kind == Xor {
                    Expr::ExactlyOne(xs)
                } else {
                    Expr::Or(xs)
                }
            });
            Ok(match (body, cond) {
                (Some(b), Some(c)) => Some(Expr::And(vec![c, b])),
                (b, None) => b,
                (None, c) => c,
            })
        }
        And | Inhibit | PriorityAnd => {
            let mut xs = Vec::new();
            for c in &n.children {
                xs.extend(compile(c, pos)?);
            }
            Ok((!xs.is_empty()).then(|| {
                if n.kind == PriorityAnd {
                    Expr::InOrder(xs)
                } else {
                    Expr::And(xs)
                }
            }))
        }
    }
}

/// BDD level of each event: depth-first order of first appearance, which
/// keeps events of one subtree together. Events not in `expr` come last.
fn order(expr: &Expr, n: usize) -> Vec<u32> {
    fn walk(e: &Expr, level: &mut [u32], next: &mut u32) {
        match e {
            Expr::Event(i) => {
                if let Some(l) = level.get_mut(*i)
                    && *l == u32::MAX
                {
                    *l = *next;
                    *next += 1;
                }
            }
            Expr::And(xs) | Expr::Or(xs) | Expr::ExactlyOne(xs) | Expr::InOrder(xs) => {
                for x in xs {
                    walk(x, level, next);
                }
            }
        }
    }
    let mut level = vec![u32::MAX; n];
    let mut next = 0;
    walk(expr, &mut level, &mut next);
    for l in &mut level {
        if *l == u32::MAX {
            *l = next;
            next += 1;
        }
    }
    level
}

/// A reduced ordered BDD. Node 0 is false, node 1 true.
struct Bdd {
    /// Level of each event.
    level: Vec<u32>,
    /// Event at each level.
    event: Vec<usize>,
    /// (level, low, high); terminals have level `u32::MAX`.
    nodes: Vec<(u32, u32, u32)>,
    unique: HashMap<(u32, u32, u32), u32>,
    ite: HashMap<(u32, u32, u32), u32>,
}

const F: u32 = 0;
const T: u32 = 1;

impl Bdd {
    fn new(level: Vec<u32>) -> Self {
        let mut event = vec![0; level.len()];
        for (i, &l) in level.iter().enumerate() {
            if let Some(e) = event.get_mut(l as usize) {
                *e = i;
            }
        }
        Bdd {
            level,
            event,
            nodes: vec![(u32::MAX, F, F), (u32::MAX, T, T)],
            unique: HashMap::new(),
            ite: HashMap::new(),
        }
    }

    fn mk(&mut self, level: u32, lo: u32, hi: u32) -> Result<u32> {
        if lo == hi {
            return Ok(lo);
        }
        if let Some(&n) = self.unique.get(&(level, lo, hi)) {
            return Ok(n);
        }
        if self.nodes.len() >= MAX_BDD_NODES {
            return Err(Error::TooLarge(format!(
                "the exact XOR analysis needs more than {MAX_BDD_NODES} decision diagram nodes"
            )));
        }
        let n = u32::try_from(self.nodes.len())
            .map_err(|_| Error::TooLarge("decision diagram too large".into()))?;
        self.nodes.push((level, lo, hi));
        self.unique.insert((level, lo, hi), n);
        Ok(n)
    }

    fn level_of(&self, n: u32) -> u32 {
        self.nodes[n as usize].0
    }

    /// Low and high cofactors of `n` at `level`.
    fn cofactors(&self, n: u32, level: u32) -> (u32, u32) {
        let (l, lo, hi) = self.nodes[n as usize];
        if l == level { (lo, hi) } else { (n, n) }
    }

    /// If-then-else: `f ? g : h`.
    fn ite(&mut self, f: u32, g: u32, h: u32) -> Result<u32> {
        if f == T {
            return Ok(g);
        }
        if f == F {
            return Ok(h);
        }
        if g == h {
            return Ok(g);
        }
        if g == T && h == F {
            return Ok(f);
        }
        if let Some(&r) = self.ite.get(&(f, g, h)) {
            return Ok(r);
        }
        let top = self.level_of(f).min(self.level_of(g)).min(self.level_of(h));
        let (f0, f1) = self.cofactors(f, top);
        let (g0, g1) = self.cofactors(g, top);
        let (h0, h1) = self.cofactors(h, top);
        let lo = self.ite(f0, g0, h0)?;
        let hi = self.ite(f1, g1, h1)?;
        let r = self.mk(top, lo, hi)?;
        self.ite.insert((f, g, h), r);
        Ok(r)
    }

    fn build(&mut self, e: &Expr) -> Result<u32> {
        match e {
            Expr::Event(i) => {
                let l = *self
                    .level
                    .get(*i)
                    .ok_or_else(|| Error::Parse(format!("event index {i} out of range")))?;
                self.mk(l, F, T)
            }
            Expr::And(xs) | Expr::InOrder(xs) => {
                let mut acc = T;
                for x in xs {
                    let b = self.build(x)?;
                    acc = self.ite(acc, b, F)?;
                }
                Ok(acc)
            }
            Expr::Or(xs) => {
                let mut acc = F;
                for x in xs {
                    let b = self.build(x)?;
                    acc = self.ite(acc, T, b)?;
                }
                Ok(acc)
            }
            Expr::ExactlyOne(xs) => {
                // none: no input so far; one: exactly one input so far.
                let (mut none, mut one) = (T, F);
                for x in xs {
                    let b = self.build(x)?;
                    one = self.ite(b, none, one)?;
                    let not_b = self.ite(b, F, T)?;
                    none = self.ite(none, not_b, F)?;
                }
                Ok(one)
            }
        }
    }

    /// Nodes are created after their children, so one pass in index order.
    fn probability(&self, root: u32, probs: &[f64]) -> f64 {
        let mut p = vec![0.0f64; self.nodes.len()];
        p[T as usize] = 1.0;
        for (n, &(level, lo, hi)) in self.nodes.iter().enumerate().skip(2) {
            let q = self
                .event
                .get(level as usize)
                .and_then(|&e| probs.get(e))
                .copied()
                .unwrap_or(0.0);
            p[n] = q * p[hi as usize] + (1.0 - q) * p[lo as usize];
        }
        p[root as usize]
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::float_cmp)]
mod tests {
    use super::*;

    fn ev(i: usize) -> Expr {
        Expr::Event(i)
    }

    /// Sum over all event states of the probability of those that hold.
    fn brute(e: &Expr, probs: &[f64]) -> f64 {
        let n = probs.len();
        let mut total = 0.0;
        for bits in 0u32..(1 << n) {
            let failed: Vec<bool> = (0..n).map(|i| bits >> i & 1 == 1).collect();
            if e.holds(&failed) {
                total += failed
                    .iter()
                    .zip(probs)
                    .map(|(&f, &p)| if f { p } else { 1.0 - p })
                    .product::<f64>();
            }
        }
        total
    }

    #[test]
    fn xor_of_two_certain_events_never_occurs() {
        let e = Expr::ExactlyOne(vec![ev(0), ev(1)]);
        assert_eq!(e.probability(&[1.0, 1.0]).unwrap(), 0.0);
        assert!((e.probability(&[0.5, 0.5]).unwrap() - 0.5).abs() < 1e-15);
        // P(A) + P(B) - 2 P(A) P(B)
        let p = e.probability(&[0.1, 0.2]).unwrap();
        assert!((p - (0.1 + 0.2 - 2.0 * 0.02)).abs() < 1e-15, "{p}");
    }

    #[test]
    fn xor_of_an_event_with_itself_never_occurs() {
        let e = Expr::ExactlyOne(vec![ev(0), Expr::And(vec![ev(0), ev(1)])]);
        // A xor (A and B) = A and not B
        let p = e.probability(&[0.3, 0.4]).unwrap();
        assert!((p - 0.3 * 0.6).abs() < 1e-15, "{p}");
    }

    #[test]
    fn events_are_ordered_by_first_appearance_then_the_rest() {
        let e = Expr::Or(vec![
            Expr::And(vec![ev(3), ev(1)]),
            Expr::ExactlyOne(vec![ev(1), ev(4)]),
        ]);
        // 3, 1, 4 in the expression; 0, 2 and 5 after them in index order.
        assert_eq!(order(&e, 6), vec![3, 1, 4, 0, 2, 5]);
    }

    #[test]
    fn exactly_one_of_three() {
        let e = Expr::ExactlyOne(vec![ev(0), ev(1), ev(2)]);
        assert!(!e.holds(&[true, true, true]));
        assert!(!e.holds(&[true, false, true]));
        assert!(e.holds(&[false, false, true]));
        assert!(!e.holds(&[false, false, false]));
        let probs = [0.1, 0.5, 0.7];
        let p = e.probability(&probs).unwrap();
        assert!((p - brute(&e, &probs)).abs() < 1e-15);
    }

    #[test]
    fn bdd_agrees_with_enumeration_on_random_expressions() {
        let mut x: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            usize::try_from(x % n).unwrap()
        };
        fn random(depth: u32, events: usize, next: &mut dyn FnMut(u64) -> usize) -> Expr {
            if depth == 0 || next(4) == 0 {
                return Expr::Event(next(events as u64));
            }
            let kids = (0..1 + next(3))
                .map(|_| random(depth - 1, events, next))
                .collect();
            match next(3) {
                0 => Expr::And(kids),
                1 => Expr::Or(kids),
                _ => Expr::ExactlyOne(kids),
            }
        }
        for _ in 0..500 {
            let events = 1 + next(7);
            let e = random(4, events, &mut next);
            let probs: Vec<f64> = (0..events).map(|_| next(1001) as f64 / 1000.0).collect();
            let (got, want) = (e.probability(&probs).unwrap(), brute(&e, &probs));
            assert!(
                (got - want).abs() < 1e-12,
                "{e:?} {probs:?}: {got} != {want}"
            );
        }
    }
}
