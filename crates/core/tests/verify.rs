//! Independent brute-force verification of the analysis engine.
//!
//! The oracle evaluates the fault-tree boolean function by truth table over the
//! primary events, mirroring `eval_tree` in OpenFTA's `treeUtil.c`:
//!
//! * intermediate events and transfer-out markers are transparent (the C
//!   "processing pointers" skip them),
//! * AND / INHIBIT / PRIORITY-AND = conjunction, OR / XOR = disjunction for
//!   the cut sets; for the top probability and Monte Carlo a XOR holds when
//!   exactly one input does (#201) and a PRIORITY-AND only when its inputs
//!   fail from left to right ([`Oracle::ordered`] enumerates failure orders),
//! * an analysed condition as first child of an OR/XOR must hold (it is ANDed
//!   with the rest), a not-analysed condition as first child is ignored,
//! * a transfer-in evaluates the head of the transferred tree.
//!
//! Everything derived (minimal cut sets, exact probability, importance) is
//! recomputed from the truth table and compared with the library.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use ftar_core::analysis::{
    CutSet, PriorityAndReading, ProbabilityOptions, minimal_cut_sets, minimal_cut_sets_limited,
    probability_report,
};
use ftar_core::model::{EventType, Node};
use ftar_core::montecarlo::{Method, MonteCarloOptions, simulate};
use ftar_core::parse::parse_fta;
use ftar_core::project::Project;

// ------------------------------------------------------------------ PRNG

struct Prng(u64);
impl Prng {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, pct: usize) -> bool {
        self.below(100) < pct
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

// ---------------------------------------------------------------- oracle

type Resolver<'a> = &'a dyn Fn(&str) -> Node;

/// The children the C code sees: intermediates spliced in, transfer-outs dropped.
fn flatten(children: &[Node]) -> Vec<&Node> {
    let mut out = Vec::new();
    for c in children {
        match c.kind {
            EventType::Intermediate => out.extend(flatten(&c.children)),
            EventType::TransferOut => {}
            _ => out.push(c),
        }
    }
    out
}

/// The process tree: what `eval_tree` walks, with transfers resolved.
enum Proc {
    Leaf(String),
    True,
    Or {
        cond: Option<Box<Proc>>,
        kids: Vec<Proc>,
        xor: bool,
    },
    And(Vec<Proc>),
    /// PRIORITY-AND: AND in the truth table, inputs in order in [`since`].
    InOrder(Vec<Proc>),
}

fn compile(n: &Node, res: Resolver) -> Proc {
    use EventType::*;
    match n.kind {
        Basic | Undeveloped | External | Dormant | ConditionAnalysed => Proc::Leaf(n.id.clone()),
        ConditionNotAnalysed => Proc::True,
        Or | Xor => {
            let ch = flatten(&n.children);
            let mut i = 0;
            let mut cond = None;
            if ch[0].kind == ConditionAnalysed {
                cond = Some(Box::new(compile(ch[0], res)));
                i = 1;
            }
            if ch.get(i).is_some_and(|c| c.kind == ConditionNotAnalysed) {
                i += 1;
            }
            Proc::Or {
                cond,
                kids: ch[i..].iter().map(|c| compile(c, res)).collect(),
                xor: n.kind == Xor,
            }
        }
        And | Inhibit | PriorityAnd => {
            let ch = flatten(&n.children);
            let i = usize::from(ch[0].kind == ConditionNotAnalysed);
            let kids = ch[i..].iter().map(|c| compile(c, res)).collect();
            if n.kind == PriorityAnd {
                Proc::InOrder(kids)
            } else {
                Proc::And(kids)
            }
        }
        TransferIn => {
            let sub = res(&n.id);
            compile(flatten(std::slice::from_ref(&sub))[0], res)
        }
        Intermediate | TransferOut | Unknown => {
            panic!("unexpected node {:?} in process tree", n.kind)
        }
    }
}

/// The tree's function; with `exclusive`, a XOR holds when exactly one input does.
fn eval(p: &Proc, val: &dyn Fn(&str) -> bool, exclusive: bool) -> bool {
    match p {
        Proc::Leaf(id) => val(id),
        Proc::True => true,
        Proc::Or { cond, kids, xor } => {
            let n = kids.iter().filter(|k| eval(k, val, exclusive)).count();
            let body = if *xor && exclusive { n == 1 } else { n > 0 };
            cond.as_ref().is_none_or(|c| eval(c, val, exclusive)) && body
        }
        Proc::And(kids) | Proc::InOrder(kids) => kids.iter().all(|k| eval(k, val, exclusive)),
    }
}

/// With each event failed at `time(id)` (infinite: not failed), the time
/// since which `p` holds, XOR exclusive; infinite when it does not hold. A
/// PRIORITY-AND needs its inputs' times in non-decreasing order.
fn since(p: &Proc, time: &dyn Fn(&str) -> f64) -> f64 {
    match p {
        Proc::Leaf(id) => time(id),
        Proc::True => 0.0,
        Proc::Or { cond, kids, xor } => {
            let ts: Vec<f64> = kids.iter().map(|k| since(k, time)).collect();
            let failed: Vec<f64> = ts.iter().copied().filter(|t| t.is_finite()).collect();
            let body = if *xor {
                if failed.len() == 1 {
                    failed[0]
                } else {
                    f64::INFINITY
                }
            } else {
                failed.iter().copied().fold(f64::INFINITY, f64::min)
            };
            let c = cond.as_ref().map_or(0.0, |c| since(c, time));
            body.max(c)
        }
        Proc::And(kids) => kids.iter().map(|k| since(k, time)).fold(0.0, f64::max),
        Proc::InOrder(kids) => {
            let ts: Vec<f64> = kids.iter().map(|k| since(k, time)).collect();
            if ts.iter().all(|t| t.is_finite()) && ts.windows(2).all(|w| w[0] <= w[1]) {
                ts.last().copied().unwrap_or(0.0)
            } else {
                f64::INFINITY
            }
        }
    }
}

fn has_order(p: &Proc) -> bool {
    match p {
        Proc::Leaf(_) | Proc::True => false,
        Proc::InOrder(_) => true,
        Proc::Or { cond, kids, .. } => {
            cond.as_deref().is_some_and(has_order) || kids.iter().any(has_order)
        }
        Proc::And(kids) => kids.iter().any(has_order),
    }
}

/// Top values checked against [`Oracle::ordered`], over all tests.
static ORDERED_CHECKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Most uncertain events [`Oracle::ordered`] enumerates the orders of.
const MAX_ORDERED: usize = 7;

fn collect_ids(n: &Node, res: Resolver, out: &mut BTreeSet<String>) {
    use EventType::*;
    match n.kind {
        Basic | Undeveloped | External | Dormant | ConditionAnalysed => {
            out.insert(n.id.clone());
        }
        TransferIn => collect_ids(&res(&n.id), res, out),
        _ => {}
    }
    for c in &n.children {
        collect_ids(c, res, out);
    }
}

struct Oracle {
    ids: Vec<String>,
    /// XOR read as OR: the function the cut sets describe.
    truth: Vec<bool>,
    /// XOR as exclusive OR: the top event the probability and Monte Carlo give.
    exclusive: Vec<bool>,
    top: Proc,
    /// The tree has a PRIORITY-AND.
    order: bool,
}

impl Oracle {
    fn new(root: &Node, res: Resolver) -> Oracle {
        let mut set = BTreeSet::new();
        collect_ids(root, res, &mut set);
        let ids: Vec<String> = set.into_iter().collect();
        assert!(ids.len() <= 22, "oracle limited to 22 events");
        let index: HashMap<&str, usize> = ids
            .iter()
            .enumerate()
            .map(|(i, x)| (x.as_str(), i))
            .collect();
        let top = compile(flatten(std::slice::from_ref(root))[0], res);
        let table = |exclusive: bool| -> Vec<bool> {
            (0..1usize << ids.len())
                .map(|mask| {
                    let val = |id: &str| mask >> index[id] & 1 == 1;
                    eval(&top, &val, exclusive)
                })
                .collect()
        };
        let (truth, exclusive) = (table(false), table(true));
        let order = has_order(&top);
        Oracle {
            ids,
            truth,
            exclusive,
            top,
            order,
        }
    }

    /// With PRIORITY-AND in order: P(top) and, per event, P(top and event
    /// failed); `None` past [`MAX_ORDERED`] uncertain events.
    ///
    /// Event `i` fails at an exponential time with rate `-ln(1 - p_i)` per
    /// unit time; a certain event at time 0 (ties count as in order). Every
    /// sequence of uncertain failures by the unit time is enumerated; its
    /// probability (exactly these events failed, in this order) is the
    /// probability of the matching path of a pure-birth Markov chain,
    /// computed by uniformization: with `q` the total rate, `P = Σ_n
    /// Poisson(n; q) a_n` where `a_n` is the chance that `n` uniformized steps
    /// followed the path.
    fn ordered(&self, probs: &[f64]) -> Option<(f64, Vec<f64>)> {
        let n = self.ids.len();
        let rate: Vec<f64> = probs.iter().map(|&p| -(-p).ln_1p()).collect();
        let live: Vec<usize> = (0..n)
            .filter(|&i| probs[i] > 0.0 && probs[i] < 1.0)
            .collect();
        if live.len() > MAX_ORDERED {
            return None;
        }
        let q: f64 = live.iter().map(|&i| rate[i]).sum();
        let steps = (q + 12.0 * q.sqrt() + 40.0).ceil() as usize;
        // Poisson weights, in logs so that a large q does not underflow.
        let mut w = Vec::with_capacity(steps + 1);
        let mut lw = -q;
        for k in 0..=steps {
            if k > 0 {
                lw += q.ln() - (k as f64).ln();
            }
            w.push(lw.exp());
        }
        let mut a = vec![0.0; steps + 1];
        a[0] = 1.0;
        let mut acc = Acc {
            top: 0.0,
            joint: vec![0.0; n],
            total: 0.0,
        };
        self.walk(probs, &rate, &live, q, &w, &mut Vec::new(), &a, &mut acc);
        assert!(
            (acc.total - 1.0).abs() < 1e-9,
            "ordered oracle: sequences sum to {}",
            acc.total
        );
        Some((acc.top, acc.joint))
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(
        &self,
        probs: &[f64],
        rate: &[f64],
        live: &[usize],
        q: f64,
        w: &[f64],
        seq: &mut Vec<usize>,
        a: &[f64],
        acc: &mut Acc,
    ) {
        let p: f64 = w.iter().zip(a).map(|(w, a)| w * a).sum();
        acc.total += p;
        let time = |id: &str| {
            let i = self.ids.iter().position(|x| x == id).unwrap();
            if probs[i] >= 1.0 {
                0.0
            } else {
                seq.iter()
                    .position(|&j| j == i)
                    .map_or(f64::INFINITY, |r| (r + 1) as f64)
            }
        };
        if since(&self.top, &time).is_finite() {
            acc.top += p;
            for (i, j) in acc.joint.iter_mut().enumerate() {
                if probs[i] >= 1.0 || seq.contains(&i) {
                    *j += p;
                }
            }
        }
        for &e in live {
            if seq.contains(&e) {
                continue;
            }
            // Rate still to fail once `e` has: stay with 1 - rest / q.
            let rest: f64 = live
                .iter()
                .filter(|&&i| i != e && !seq.contains(&i))
                .map(|&i| rate[i])
                .sum();
            let mut b = vec![0.0; a.len()];
            for k in 1..a.len() {
                b[k] = b[k - 1] * (1.0 - rest / q) + a[k - 1] * rate[e] / q;
            }
            seq.push(e);
            self.walk(probs, rate, live, q, w, seq, &b, acc);
            seq.pop();
        }
    }

    /// Minimal true points of the function, as sets of event ids.
    fn min_cut_sets(&self) -> BTreeSet<CutSet> {
        let n = self.ids.len();
        // the function must be monotone for "minimal true point" to be meaningful
        for m in 0..self.truth.len() {
            if self.truth[m] {
                for b in 0..n {
                    assert!(self.truth[m | 1 << b], "function not monotone");
                }
            }
        }
        (1..self.truth.len())
            .filter(|&m| {
                self.truth[m] && (0..n).all(|b| m >> b & 1 == 0 || !self.truth[m ^ 1 << b])
            })
            .map(|m| self.mask_set(m))
            .collect()
    }

    fn mask_set(&self, m: usize) -> CutSet {
        (0..self.ids.len())
            .filter(|i| m >> i & 1 == 1)
            .map(|i| self.ids[i].clone())
            .collect()
    }

    fn mask_of(&self, cs: &CutSet) -> usize {
        cs.iter()
            .map(|id| 1usize << self.ids.iter().position(|x| x == id).unwrap())
            .sum()
    }

    /// Sum over the truth table of the probability of every state with `pred`.
    fn prob(&self, probs: &[f64], pred: impl Fn(usize) -> bool) -> f64 {
        (0..self.truth.len())
            .filter(|&m| pred(m))
            .map(|m| {
                (0..self.ids.len())
                    .map(|i| {
                        if m >> i & 1 == 1 {
                            probs[i]
                        } else {
                            1.0 - probs[i]
                        }
                    })
                    .product::<f64>()
            })
            .sum()
    }
}

type ProbMap = HashMap<String, (f64, bool)>;

/// P(failure within `t`): the value itself, or 1 - e^(-rate t) for `L` events.
fn eff(p: &ProbMap, id: &str, t: f64) -> f64 {
    let (v, l) = p[id];
    if l { 1.0 - (-v * t).exp() } else { v }
}

fn close(a: f64, b: f64, what: &str, label: &str) {
    close_to(a, b, 1e-9, what, label);
}

fn close_to(a: f64, b: f64, rel: f64, what: &str, label: &str) {
    assert!(
        (a - b).abs() <= 1e-12 + rel * a.abs().max(b.abs()),
        "{label}: {what}: {a} vs {b}"
    );
}

/// Minimal cut sets, of every order and limited to orders 1 to 4, against the oracle's.
fn check_cut_sets(label: &str, proj: &Project, want: &BTreeSet<CutSet>) {
    let got: BTreeSet<CutSet> = minimal_cut_sets(&proj.tree).unwrap().into_iter().collect();
    assert_eq!(&got, want, "{label}: minimal cut sets");
    for lim in 1..=4 {
        let w: BTreeSet<CutSet> = want.iter().filter(|c| c.len() <= lim).cloned().collect();
        let g: BTreeSet<CutSet> = minimal_cut_sets_limited(&proj.tree, lim)
            .unwrap()
            .into_iter()
            .collect();
        assert_eq!(g, w, "{label}: cut sets limited to order {lim}");
    }
}

/// Compare every analysis result of `proj` against the oracle.
/// Returns the number of minimal cut sets.
fn check(
    label: &str,
    proj: &Project,
    root: &Node,
    res: Resolver,
    probs: &ProbMap,
    t: f64,
) -> usize {
    let o = Oracle::new(root, res);
    assert!(!o.truth[0], "{label}: top event true with no failures");
    let want = o.min_cut_sets();

    // (a) minimal cut sets == minimal true points
    check_cut_sets(label, proj, &want);

    // (b) exact probability, with and without an order limit
    let p: Vec<f64> = o.ids.iter().map(|id| eff(probs, id, t)).collect();
    // With a XOR, `top` is the exclusive value of the whole tree, whatever the
    // order limit; the terms and importances still expand the cut sets (#201).
    let xor = proj.tree.has(EventType::Xor);
    // With a PRIORITY-AND in order, `top` is the ordered value of the whole
    // tree; the integration is good to about 1e-7 of it, less on steep rates.
    let ordered = if o.order { o.ordered(&p) } else { None };
    let mut checked = 0;
    for lim in [usize::MAX, 1, 2, 3] {
        let sets: Vec<CutSet> = want.iter().filter(|c| c.len() <= lim).cloned().collect();
        if sets.len() > 16 {
            continue;
        }
        checked += 1;
        let masks: Vec<usize> = sets.iter().map(|c| o.mask_of(c)).collect();
        let exact = o.prob(&p, |m| masks.iter().copied().any(|c| m & c == c));
        let opts = ProbabilityOptions {
            max_order: lim,
            terms: usize::MAX,
            unit_time: t,
        };
        let r = probability_report(&proj.tree, &proj.db, &opts).unwrap();
        assert!(r.exact, "{label}: report not exact");
        let expanded = r.partial_sums.last().copied().unwrap_or(0.0);
        close(expanded, exact, &format!("expansion (order {lim})"), label);
        let (_, in_order) = check_top(label, lim, &r, &o, &p, ordered.as_ref(), xor, exact);
        if xor {
            assert!(r.xor_exclusive, "{label}: XOR note");
        } else if lim == usize::MAX && !in_order {
            // the function itself, not only its cut-set expansion
            close(
                r.top,
                o.prob(&p, |m| o.truth[m]),
                "top vs truth table",
                label,
            );
        }

        // inclusion-exclusion terms alternate between upper and lower bounds
        for (k, ps) in r.partial_sums.iter().enumerate() {
            if k % 2 == 0 {
                assert!(
                    *ps >= exact - 1e-12,
                    "{label}: partial {k} not an upper bound"
                );
            } else {
                assert!(
                    *ps <= exact + 1e-12,
                    "{label}: partial {k} not a lower bound"
                );
            }
        }
        assert_eq!(r.cut_sets.len(), sets.len(), "{label}: cut set count");

        // (c) importance: contribution = sum of probabilities of cut sets with the event
        let mut seen = BTreeSet::new();
        for e in &r.events {
            assert!(
                seen.insert(e.id.clone()),
                "{label}: event {} listed twice",
                e.id
            );
            let i = o
                .ids
                .iter()
                .position(|x| *x == e.id)
                .expect("event not in oracle");
            let contrib: f64 = masks
                .iter()
                .filter(|&&c| c >> i & 1 == 1)
                .map(|&c| cs_prob(&o, &p, c))
                .sum();
            close(
                e.contribution,
                contrib,
                &format!("contribution of {}", e.id),
                label,
            );
            // Over the cut sets' own probability, not the XOR or ordered top:
            // the contributions read those gates as OR and AND (#224).
            let pct = if exact > 0.0 {
                100.0 * contrib / exact
            } else {
                0.0
            };
            // A subnormal top (products like 1e-300 * 1e-12 * ...) is 0 or a few
            // ulps depending on summation order, so a ratio of it means nothing.
            if exact < f64::MIN_POSITIVE {
                continue;
            }
            close(
                e.importance_pct,
                pct,
                &format!("importance of {}", e.id),
                label,
            );
        }
        assert_eq!(
            seen.len(),
            o.ids.len(),
            "{label}: events in report vs oracle"
        );
    }
    assert!(checked > 0, "{label}: nothing checked");
    want.len()
}

/// The top value `r` must have, compared with it: the ordered value with a
/// PRIORITY-AND read in order, else the exclusive (XOR) or cut-set value.
/// Returns it and whether it was read in order.
#[allow(clippy::too_many_arguments)]
fn check_top(
    label: &str,
    lim: usize,
    r: &ftar_core::analysis::ProbabilityReport,
    o: &Oracle,
    p: &[f64],
    ordered: Option<&(f64, Vec<f64>)>,
    xor: bool,
    exact: f64,
) -> (f64, bool) {
    assert_eq!(
        r.priority_and.is_some(),
        o.order,
        "{label}: PRIORITY-AND note"
    );
    let exclusive = || o.prob(p, |m| o.exclusive[m]);
    if r.priority_and != Some(PriorityAndReading::Ordered) {
        let top = if xor { exclusive() } else { exact };
        close(r.top, top, &format!("top (order {lim})"), label);
        return (top, false);
    }
    // The whole tree in order, whatever the order limit.
    match ordered {
        Some((v, _)) => {
            ORDERED_CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            close_to(
                r.top,
                *v,
                1e-5,
                &format!("ordered top (order {lim})"),
                label,
            );
            (*v, true)
        }
        None => {
            // Too many events for the oracle: without a XOR, the order only
            // takes cases away from the AND.
            let and = o.prob(p, |m| o.truth[m]);
            if !xor {
                assert!(r.top <= and + 1e-12, "{label}: ordered top above AND");
            }
            (r.top, true)
        }
    }
}

/// Probability that all events of cut set `c` fail.
fn cs_prob(o: &Oracle, p: &[f64], c: usize) -> f64 {
    (0..o.ids.len())
        .filter(|i| c >> i & 1 == 1)
        .map(|i| p[i])
        .product()
}

struct Acc {
    top: f64,
    joint: Vec<f64>,
    total: f64,
}

// ------------------------------------------------------- random generation

fn node(kind: EventType, id: &str, children: Vec<Node>) -> Node {
    Node {
        kind,
        modifier: None,
        id: id.into(),
        text: String::new(),
        children,
    }
}

struct Gen<'a> {
    rng: &'a mut Prng,
    events: Vec<(String, EventType)>,
    conds: Vec<String>,
    /// Mostly PRIORITY-AND gates, small, events mostly taken in turn so
    /// that gate inputs seldom share one.
    ordered: bool,
    next: usize,
}

impl Gen<'_> {
    fn event(&mut self) -> Node {
        let i = if self.ordered && !self.rng.chance(15) {
            self.next += 1;
            self.next % self.events.len()
        } else {
            self.rng.below(self.events.len())
        };
        let (id, k) = self.events[i].clone();
        node(k, &id, vec![])
    }

    fn child(&mut self, depth: u32, targets: &[usize]) -> Node {
        let r = self.rng.below(100);
        let (leaf, deep) = if self.ordered { (65, 2) } else { (50, 3) };
        if r < leaf || depth >= deep {
            self.event()
        } else if r < 85 || targets.is_empty() {
            let g = self.gate(depth + 1, targets);
            wrap(g, None)
        } else {
            let k = targets[self.rng.below(targets.len())];
            node(EventType::TransferIn, &format!("sub{k}.fta"), vec![])
        }
    }

    fn gate(&mut self, depth: u32, targets: &[usize]) -> Node {
        use EventType::*;
        let kind = if self.ordered {
            [PriorityAnd, Or, PriorityAnd, And, Xor, Inhibit, PriorityAnd][self.rng.below(7)]
        } else {
            [And, Or, Xor, Inhibit, PriorityAnd, Or, And][self.rng.below(7)]
        };
        let mut kids = Vec::new();
        if matches!(kind, Or | Xor) && self.rng.chance(25) {
            let c = self.conds[self.rng.below(self.conds.len())].clone();
            kids.push(node(ConditionAnalysed, &c, vec![]));
            if self.rng.chance(30) {
                kids.push(node(ConditionNotAnalysed, "n0", vec![]));
            }
        } else if self.rng.chance(15) {
            kids.push(node(ConditionNotAnalysed, "n0", vec![]));
        }
        for _ in 0..2 + self.rng.below(if self.ordered { 2 } else { 3 }) {
            kids.push(self.child(depth, targets));
        }
        node(kind, "", kids)
    }
}

/// `M [T marker?] gate` as it appears in OpenFTA files.
fn wrap(gate: Node, marker: Option<&str>) -> Node {
    let mut kids = Vec::new();
    if let Some(m) = marker {
        kids.push(node(EventType::TransferOut, m, vec![]));
    }
    kids.push(gate);
    node(EventType::Intermediate, "", kids)
}

fn write_node(n: &Node, out: &mut String) {
    use EventType::*;
    let id = if n.id.is_empty() { "NULL" } else { &n.id };
    let nk = if matches!(n.kind, Basic | TransferIn | TransferOut) {
        0
    } else {
        n.children.len()
    };
    out.push_str(&format!("{} {} {}\n", n.kind.code(), id, nk));
    if n.kind == Intermediate {
        out.push_str("0\n");
    }
    for c in &n.children {
        write_node(c, out);
    }
}

fn tree_text(root: &Node) -> String {
    let mut s = String::from("gen.ped\nS NULL 0\n0\n");
    write_node(root, &mut s);
    s
}

fn temp_dir(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct Case {
    dir: PathBuf,
    main: Node,
    subs: Vec<Node>,
    probs: ProbMap,
    unit_time: f64,
}

fn random_case(seed: u64, name: &str) -> Case {
    random_case_with(seed, name, false)
}

/// Probabilities (or rates, for `L` events) at the edges, where divisions by a
/// probability, a failure count or `1 - p` go wrong.
const EDGE_PROBS: [f64; 6] = [0.0, 1.0, 1e-300, 1e-12, 1.0 - 1e-15, 0.5];
const EDGE_RATES: [f64; 4] = [0.0, 1e-300, 1e-12, 1e3];

/// `edge`: one to four events, many with an edge probability from `EDGE_PROBS`.
fn random_case_with(seed: u64, name: &str, edge: bool) -> Case {
    random_case_mode(seed, name, edge, false)
}

/// `ordered`: two to five events and mostly PRIORITY-AND gates, small enough
/// for [`Oracle::ordered`].
fn random_case_mode(seed: u64, name: &str, edge: bool, ordered: bool) -> Case {
    let mut rng = Prng(seed);
    let nev = if edge {
        1 + rng.below(4)
    } else if ordered {
        3 + rng.below(4)
    } else {
        4 + rng.below(6)
    };
    let kinds = [
        EventType::Basic,
        EventType::Basic,
        EventType::Undeveloped,
        EventType::External,
    ];
    let events: Vec<(String, EventType)> = (0..nev)
        .map(|i| (format!("e{i}"), kinds[rng.below(kinds.len())]))
        .collect();
    let conds: Vec<String> = (0..2).map(|i| format!("c{i}")).collect();

    let mut probs = ProbMap::new();
    let mut ped = String::new();
    let mut add = |id: &str, tc: char, rng: &mut Prng| {
        let l = rng.chance(25);
        let v = if edge && rng.chance(60) {
            if l {
                EDGE_RATES[rng.below(EDGE_RATES.len())]
            } else {
                EDGE_PROBS[rng.below(EDGE_PROBS.len())]
            }
        } else if l {
            0.01 + 0.4 * rng.unit()
        } else {
            0.02 + 0.5 * rng.unit()
        };
        probs.insert(id.to_string(), (v, l));
        ped.push_str(&format!(
            "{id};;{tc} ;desc;{v:e};{};\n",
            if l { 'L' } else { ' ' }
        ));
    };
    for (id, k) in &events {
        add(id, k.code(), &mut rng);
    }
    for c in &conds {
        add(c, 'C', &mut rng);
    }
    ped.push_str("n0;;N ;not analysed;0.5; ;\n");

    let mut g = Gen {
        rng: &mut rng,
        events,
        conds,
        ordered,
        next: 0,
    };
    let nsubs = g.rng.below(3);
    let mut subs: Vec<Option<Node>> = vec![None; nsubs];
    for k in (0..nsubs).rev() {
        let targets: Vec<usize> = (k + 1..nsubs).collect();
        subs[k] = Some(wrap(g.gate(1, &targets), Some(&format!("sub{k}.fta"))));
    }
    let subs: Vec<Node> = subs.into_iter().map(Option::unwrap).collect();
    let targets: Vec<usize> = (0..nsubs).collect();
    let main = wrap(
        g.gate(0, &targets),
        if g.rng.chance(30) {
            Some("main.fta")
        } else {
            None
        },
    );
    let unit_time = 0.5 + 2.5 * rng.unit();

    let dir = temp_dir(name);
    std::fs::write(dir.join("gen.ped"), ped).unwrap();
    std::fs::write(dir.join("main.fta"), tree_text(&main)).unwrap();
    for (k, s) in subs.iter().enumerate() {
        std::fs::write(dir.join(format!("sub{k}.fta")), tree_text(s)).unwrap();
    }
    Case {
        dir,
        main,
        subs,
        probs,
        unit_time,
    }
}

#[test]
fn random_trees_match_truth_table() {
    let mut total_sets = 0;
    let mut nontrivial = 0;
    let mut with_transfer = 0;
    for seed in 0..300u64 {
        let c = random_case(0xF7A4_0000 + seed, &format!("rand_{seed}"));
        let proj = Project::load(c.dir.join("main.fta")).unwrap();
        let res = |n: &str| -> Node {
            let k: usize = n
                .trim_start_matches("sub")
                .trim_end_matches(".fta")
                .parse()
                .unwrap();
            c.subs[k].clone()
        };
        let label = format!("seed {seed} ({})", c.dir.display());
        // only trees whose top event can occur are interesting
        let o = Oracle::new(&c.main, &res);
        if !o.truth.iter().any(|&b| b) {
            continue;
        }
        let n = check(&label, &proj, &c.main, &res, &c.probs, c.unit_time);
        total_sets += n;
        nontrivial += usize::from(n > 1);
        with_transfer += usize::from(!c.subs.is_empty());
        let _ = std::fs::remove_dir_all(&c.dir);
    }
    assert!(
        total_sets > 300 && nontrivial > 150 && with_transfer > 100,
        "{total_sets} {nontrivial} {with_transfer}"
    );
}

/// Small trees full of PRIORITY-AND gates: the ordered top value against the
/// enumeration of failure orders, and the fallback to AND when inputs share
/// events.
#[test]
fn random_ordered_trees_match_the_order_oracle() {
    let mut fallback = 0;
    for seed in 0..300u64 {
        let c = random_case_mode(0x0BDE_0000 + seed, &format!("ord_{seed}"), false, true);
        let proj = Project::load(c.dir.join("main.fta")).unwrap();
        let res = |n: &str| -> Node {
            let k: usize = n
                .trim_start_matches("sub")
                .trim_end_matches(".fta")
                .parse()
                .unwrap();
            c.subs[k].clone()
        };
        let label = format!("ordered seed {seed} ({})", c.dir.display());
        let o = Oracle::new(&c.main, &res);
        if o.truth.iter().any(|&b| b) {
            check(&label, &proj, &c.main, &res, &c.probs, c.unit_time);
            let r =
                probability_report(&proj.tree, &proj.db, &ProbabilityOptions::default()).unwrap();
            fallback += usize::from(matches!(r.priority_and, Some(PriorityAndReading::AsAnd(_))));
        }
        let _ = std::fs::remove_dir_all(&c.dir);
    }
    // Other tests only add to the count.
    let ordered = ORDERED_CHECKS.load(std::sync::atomic::Ordering::Relaxed);
    assert!(ordered > 250, "only {ordered} ordered values checked");
    assert!(fallback > 20, "only {fallback} trees fell back to AND");
}

#[test]
fn random_trees_monte_carlo_agrees_with_truth_table() {
    let mut compared = 0;
    let mut compared_ordered = 0;
    for seed in 0..24u64 {
        let c = random_case(0xB10C_0000 + seed, &format!("mc_{seed}"));
        let proj = Project::load(c.dir.join("main.fta")).unwrap();
        let res = |n: &str| -> Node {
            let k: usize = n
                .trim_start_matches("sub")
                .trim_end_matches(".fta")
                .parse()
                .unwrap();
            c.subs[k].clone()
        };
        let o = Oracle::new(&c.main, &res);
        let p: Vec<f64> = o
            .ids
            .iter()
            .map(|id| eff(&c.probs, id, c.unit_time))
            .collect();
        // Monte Carlo always simulates a PRIORITY-AND in order.
        let ordered = if o.order {
            match o.ordered(&p) {
                Some(v) => Some(v),
                None => continue,
            }
        } else {
            None
        };
        let exact = ordered
            .as_ref()
            .map_or_else(|| o.prob(&p, |m| o.exclusive[m]), |(v, _)| *v);
        if exact < 0.02 {
            continue;
        }
        compared_ordered += usize::from(ordered.is_some());
        let trials = 200_000;
        for method in [Method::FirstFailure, Method::Direct] {
            let opts = MonteCarloOptions {
                trials,
                unit_time: c.unit_time,
                seed: seed + 1,
                method,
            };
            let r = simulate(&proj.tree, &proj.db, &opts).unwrap();
            let tol = 6.0 * (exact * (1.0 - exact) / trials as f64).sqrt() + 1e-4;
            assert!(
                (r.probability - exact).abs() < tol,
                "seed {seed} {method:?}: {} vs {exact}",
                r.probability
            );
            close(
                r.any_component_failure,
                1.0 - p.iter().map(|x| 1.0 - x).product::<f64>(),
                "any component failure",
                "mc",
            );
            // event_failures / trials estimates P(top and event failed)
            for (id, n) in &r.event_failures {
                let i = o.ids.iter().position(|x| x == id).unwrap();
                let joint = ordered.as_ref().map_or_else(
                    || o.prob(&p, |m| o.exclusive[m] && m >> i & 1 == 1),
                    |(_, j)| j[i],
                );
                let est = r.bas_prob * *n as f64 / trials as f64;
                let tol = 6.0 * (joint * (1.0 - joint) / trials as f64).sqrt() + 1e-4;
                assert!(
                    (est - joint).abs() < tol,
                    "seed {seed} {method:?} event {id}: {est} vs {joint}"
                );
            }
        }
        compared += 1;
        let _ = std::fs::remove_dir_all(&c.dir);
    }
    assert!(compared >= 5, "only {compared} trees compared");
    assert!(
        compared_ordered >= 1,
        "no tree with a PRIORITY-AND compared"
    );
}

/// Small trees with probabilities at the edges (0, 1, 1e-300, ...): every
/// analysis agrees with the truth table where the top event can occur, and every
/// report is produced without a panic, NaN or inf (`fmt_e` asserts finiteness in
/// debug builds). OpenFTA's Monte Carlo divides by zero on such trees
/// (docs/VERIFICATION.md item 21).
#[test]
fn edge_probability_trees_stay_finite() {
    use ftar_core::report::{ReportKind, ReportParams, generate};
    let mut checked = 0;
    for seed in 0..300u64 {
        let c = random_case_with(0xED6E_0000 + seed, &format!("edge_{seed}"), true);
        let proj = Project::load(c.dir.join("main.fta")).unwrap();
        let res = |n: &str| -> Node {
            let k: usize = n
                .trim_start_matches("sub")
                .trim_end_matches(".fta")
                .parse()
                .unwrap();
            c.subs[k].clone()
        };
        let label = format!("edge seed {seed} ({})", c.dir.display());
        let o = Oracle::new(&c.main, &res);
        if o.truth.iter().any(|&b| b) {
            check(&label, &proj, &c.main, &res, &c.probs, c.unit_time);
            checked += 1;
        }
        for method in [Method::FirstFailure, Method::Direct] {
            for trials in [0, 1, 100] {
                let mc = MonteCarloOptions {
                    trials,
                    unit_time: c.unit_time,
                    seed,
                    method,
                };
                let r = simulate(&proj.tree, &proj.db, &mc).unwrap();
                let what = format!("{label} {method:?} trials={trials}");
                assert!(
                    r.probability.is_finite() && r.std_error.is_finite(),
                    "{what}: {r:?}"
                );
                assert!((0.0..=1.0).contains(&r.probability), "{what}: {r:?}");
                let params = ReportParams {
                    monte_carlo: mc,
                    ..ReportParams::default()
                };
                for kind in ReportKind::ALL {
                    let text = generate(kind, &proj.tree, &proj.db, "t", "", &params).unwrap();
                    let lower = text.to_lowercase();
                    assert!(
                        !lower.contains("nan") && !lower.contains("inf"),
                        "{what} {kind:?}:
{text}"
                    );
                }
            }
        }
        let _ = std::fs::remove_dir_all(&c.dir);
    }
    assert!(checked > 100, "only {checked} edge trees could fail");
}

// ------------------------------------------------------------ file trees

fn data(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(rel)
}

fn check_file(rel: &str, unit_time: f64) -> usize {
    let path = data(rel);
    let dir = path.parent().unwrap().to_path_buf();
    let proj = Project::load(&path).unwrap();
    let main = parse_fta(&std::fs::read(&path).unwrap()).unwrap().root;
    let res = |name: &str| {
        parse_fta(&std::fs::read(dir.join(name)).unwrap())
            .unwrap()
            .root
    };
    let probs: ProbMap = proj
        .db
        .events
        .iter()
        .map(|(k, e)| (k.clone(), (e.probability, e.lambda == Some('L'))))
        .collect();
    check(rel, &proj, &main, &res, &probs, unit_time)
}

#[test]
fn example_trees_match_truth_table() {
    for (rel, expect_sets) in [
        ("theatre.fta", Some(2)),
        ("lift.fta", None),
        ("top.fta", Some(2)),
        ("middle.fta", Some(2)),
        ("bottom.fta", Some(2)),
        ("threemotor/Three Motor Example (Motor 2 Only).fta", None),
        ("threemotor/T.fta", None),
        ("transtest/transTest.fta", Some(1)),
        ("transtest/transTest1.fta", Some(1)),
        ("transtest/transTest2.fta", Some(1)),
    ] {
        for t in [1.0, 3.7] {
            let n = check_file(rel, t);
            if let Some(e) = expect_sets {
                assert_eq!(n, e, "{rel}: number of cut sets");
            }
        }
    }
}

#[test]
fn theatre_numbers_by_hand() {
    // TOP = AND(MAINS_FAIL, OR(RELAY_FAIL, GEN_FAIL)); GEN_FAIL is a rate event.
    let p = Project::load(data("theatre.fta")).unwrap();
    for t in [1.0, 2.5] {
        let generator = 1.0 - (-0.02f64 * t).exp();
        let (m, r) = (0.03, 0.05);
        let exact = m * (r + generator - r * generator);
        let rep = probability_report(
            &p.tree,
            &p.db,
            &ProbabilityOptions {
                unit_time: t,
                ..Default::default()
            },
        )
        .unwrap();
        close(rep.top, exact, "theatre top", "hand");
        let imp = |id: &str| rep.events.iter().find(|e| e.id == id).unwrap().clone();
        close(
            imp("MAINS_FAIL").contribution,
            m * r + m * generator,
            "MAINS contribution",
            "hand",
        );
        close(
            imp("GEN_FAIL").contribution,
            m * generator,
            "GEN contribution",
            "hand",
        );
        close(
            imp("RELAY_FAIL").importance_pct,
            100.0 * m * r / exact,
            "RELAY importance",
            "hand",
        );
    }
}

// ------------------------------------------------------------ regressions

/// OpenFTA's `load_item` replaces the type letter in the `.fta` file by the type
/// stored in the tree's own primary event database.
#[test]
fn ped_type_overrides_tree_type() {
    let dir = temp_dir("ped_override");
    std::fs::write(
        dir.join("t.fta"),
        "t.ped\nS NULL 0\n0\nM NULL 1\n0\nA NULL 2\nB b 0\nB a 0\n",
    )
    .unwrap();
    // b is a not-analysed condition according to the database, so AND ignores it
    std::fs::write(dir.join("t.ped"), "a;;B ;;0.1; ;\nb;;N ;;0.2; ;\n").unwrap();
    let p = Project::load(dir.join("t.fta")).unwrap();
    let cs = minimal_cut_sets(&p.tree).unwrap();
    assert_eq!(cs, vec![CutSet::from(["a".to_string()])]);

    std::fs::write(
        dir.join("c.fta"),
        "c.ped\nS NULL 0\n0\nM NULL 1\n0\nO NULL 3\nB c 0\nB x 0\nB y 0\n",
    )
    .unwrap();
    // c is an analysed condition according to the database: (x + y) . c
    std::fs::write(
        dir.join("c.ped"),
        "c;;C ;;0.5; ;\nx;;B ;;0.1; ;\ny;;B ;;0.2; ;\n",
    )
    .unwrap();
    let p = Project::load(dir.join("c.fta")).unwrap();
    let cs: BTreeSet<CutSet> = minimal_cut_sets(&p.tree).unwrap().into_iter().collect();
    let want: BTreeSet<CutSet> = [["c", "x"], ["c", "y"]]
        .iter()
        .map(|s| s.iter().map(|e| e.to_string()).collect())
        .collect();
    assert_eq!(cs, want);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `n` levels: alternating intermediate events and OR gates above one basic event.
fn chain(n: usize, leaf: &str) -> String {
    let mut s = String::from("NULL\nS NULL 0\n0\n");
    for i in 0..n - 1 {
        if i % 2 == 0 {
            s.push_str(&format!("M G{i} 1\n1 x\n"));
        } else {
            s.push_str("O NULL 1\n");
        }
    }
    s.push_str(leaf);
    s.push('\n');
    s
}

/// Trees near `MAX_DEPTH` need the 8 MiB stack the binaries run with
/// (test threads get 2 MiB).
#[test]
fn nesting_depth_is_limited() {
    std::thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(nesting_depth_body)
        .unwrap()
        .join()
        .unwrap();
}

fn nesting_depth_body() {
    use ftar_core::model::MAX_DEPTH;
    let t = parse_fta(chain(MAX_DEPTH, "B L 0").as_bytes()).unwrap();
    assert_eq!(t.root.depth(), MAX_DEPTH);
    let e = parse_fta(chain(MAX_DEPTH + 1, "B L 0").as_bytes()).unwrap_err();
    assert!(e.to_string().contains("levels deep"), "{e}");
    // far beyond the limit: still an error, not a stack overflow
    let e = parse_fta(chain(200_001, "B L 0").as_bytes()).unwrap_err();
    assert!(e.to_string().contains("levels deep"), "{e}");

    // Two files each within the limit, joined by a transfer-in, exceed it.
    let dir = temp_dir("depth_transfer");
    std::fs::write(dir.join("a.fta"), chain(MAX_DEPTH - 1, "I b.fta 0")).unwrap();
    std::fs::write(dir.join("b.fta"), chain(MAX_DEPTH - 1, "B L 0")).unwrap();
    let e = Project::load(dir.join("a.fta")).unwrap_err();
    assert!(e.to_string().contains("levels deep"), "{e}");

    // Edits cannot build a deeper tree either. The OR gate at level
    // MAX_DEPTH - 2 sits at a path of MAX_DEPTH - 3 zeros.
    use ftar_core::edit::{EditError, append_child, new_node};
    let mut t = parse_fta(chain(MAX_DEPTH, "B L 0").as_bytes()).unwrap();
    let gate = vec![0; MAX_DEPTH - 3];
    assert_eq!(
        ftar_core::edit::node_at(&t, &gate).unwrap().kind,
        EventType::Or
    );
    let subtree = |levels: usize| {
        // M -> B (2 levels) or M -> O -> B (3 levels)
        let mut m = new_node(EventType::Intermediate, "N");
        let leaf = new_node(EventType::Basic, "K");
        if levels == 2 {
            m.children.push(leaf);
        } else {
            let mut o = new_node(EventType::Or, "");
            o.children.push(leaf);
            m.children.push(o);
        }
        m
    };
    assert_eq!(
        append_child(&mut t.clone(), &gate, subtree(3)),
        Err(EditError::TooDeep)
    );
    assert!(append_child(&mut t, &gate, subtree(2)).is_ok());
    assert_eq!(t.root.depth(), MAX_DEPTH);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn confined_load_ignores_files_outside_the_root() {
    use ftar_core::project::LoadOptions;
    let dir = temp_dir("confined_load");
    let root = dir.join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(dir.join("out.ped"), "L;;B ;;0.9; ;\n").unwrap();
    std::fs::write(
        root.join("t.fta"),
        chain(3, "B L 0").replace("NULL\nS", "../out.ped\nS"),
    )
    .unwrap();
    let opts = LoadOptions::confined(&root).unwrap();
    assert!(
        Project::load_with(root.join("t.fta"), &opts)
            .unwrap()
            .db
            .events
            .is_empty()
    );
    // unconfined, the database is found as before
    assert_eq!(
        Project::load(root.join("t.fta")).unwrap().db.events.len(),
        1
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Neighbouring seeds used to collapse onto the same generator state (`seed | 1`).
#[test]
fn monte_carlo_neighbouring_seeds_differ() {
    let p = Project::load(data("theatre.fta")).unwrap();
    let run = |seed| {
        let r = simulate(
            &p.tree,
            &p.db,
            &MonteCarloOptions {
                trials: 200_000,
                seed,
                ..Default::default()
            },
        )
        .unwrap();
        (r.system_failures, r.event_failures, r.cut_set_hits)
    };
    for (a, b) in [(0, 1), (2, 3), (10, 11)] {
        assert_ne!(run(a), run(b), "seeds {a} and {b} give identical runs");
    }
    assert_eq!(run(7), run(7));
}
