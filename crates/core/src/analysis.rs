//! Minimal cut sets, exact top-event probability and importance measures.
//!
//! Semantics follow OpenFTA's algebraic method:
//! * AND / inhibit / priority-AND → product of children
//! * OR / XOR → union of children (cut sets read XOR as OR, as in OpenFTA;
//!   the top probability of a tree with a XOR is exact, see [`crate::boolean`])
//! * an *analysed* condition as first child of an OR/XOR is ANDed with the result
//! * *not analysed* conditions and transfer-outs are ignored

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use crate::error::{Error, Result};
use crate::model::{EventType, Node, PrimaryEventDb, Tree};
pub use crate::sequence::Unordered;

/// A cut set: a set of primary event ids that together cause the top event.
///
/// Stored as one boxed slice of shared event names, sorted by name and free of
/// duplicates, so it iterates in the same order as the `BTreeSet<String>` it
/// replaced and orders (`Ord`) the same way. Each event name is allocated once
/// per analysis and shared by every cut set that contains it, so a cut set
/// costs one pointer pair per event instead of a `String` plus tree nodes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct CutSet(Box<[Arc<str>]>);

impl CutSet {
    /// Build from any events; sorts and removes duplicates.
    pub fn new<I, S>(events: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<Arc<str>>,
    {
        let mut v: Vec<Arc<str>> = events.into_iter().map(Into::into).collect();
        v.sort();
        v.dedup();
        CutSet(v.into_boxed_slice())
    }

    /// Number of events (the order of the cut set).
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Events in name order.
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &str> + DoubleEndedIterator + Clone {
        self.0.iter().map(|e| &**e)
    }

    /// True when every event of `self` is also in `other`.
    pub fn is_subset(&self, other: &CutSet) -> bool {
        let mut rest = other.0.iter();
        self.0.iter().all(|e| rest.any(|o| o == e))
    }

    /// Event names joined by `sep`.
    pub fn join(&self, sep: &str) -> String {
        self.0.join(sep)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.0.binary_search_by(|e| (**e).cmp(id)).is_ok()
    }
}

impl<S: Into<Arc<str>>> FromIterator<S> for CutSet {
    fn from_iter<I: IntoIterator<Item = S>>(iter: I) -> Self {
        CutSet::new(iter)
    }
}

impl<S: Into<Arc<str>>, const N: usize> From<[S; N]> for CutSet {
    fn from(a: [S; N]) -> Self {
        CutSet::new(a)
    }
}

/// Most cut sets the analysis holds at once (#178). An AND of ORs has as many
/// cut sets as the product of the OR sizes, so an ordinary looking tree could
/// otherwise use all memory: 10^7 cut sets took 1.4 GB. A million is about
/// 150 MB, and 50 times the largest benchmark tree.
pub const MAX_CUT_SETS: usize = 1_000_000;

fn too_many_cut_sets() -> Error {
    Error::TooLarge(format!(
        "the tree has more than {MAX_CUT_SETS} minimal cut sets; \
         set a lower maximum cut set order"
    ))
}

/// A list of cut sets that may only grow to about [`MAX_CUT_SETS`]: each time
/// it passes `next` it is minimised, and still being over the limit then is
/// an error. It never holds much more than three times the limit.
///
/// Once minimised, it keeps those sets in a trie and turns away new sets that
/// they absorb: such a set can never be minimal (#191).
struct Bounded {
    sets: Vec<Ids>,
    next: usize,
    absorbing: SetTrie,
}

impl Bounded {
    fn new() -> Self {
        Self {
            sets: Vec::new(),
            next: MAX_CUT_SETS,
            absorbing: SetTrie::default(),
        }
    }

    fn extend(&mut self, more: Vec<Ids>) -> Result<()> {
        let absorbing = &self.absorbing;
        self.sets
            .extend(more.into_iter().filter(|s| !absorbing.has_subset_of(s)));
        self.check()
    }

    /// Whether the sets minimised so far absorb `set`, so it need not be kept.
    fn absorbs(&self, set: &[u32]) -> bool {
        self.absorbing.has_subset_of(set)
    }

    /// [`Self::extend`] with sets already checked with [`Self::absorbs`].
    fn extend_unabsorbed(&mut self, more: Vec<Ids>) -> Result<()> {
        self.sets.extend(more);
        self.check()
    }

    fn check(&mut self) -> Result<()> {
        if self.sets.len() > self.next {
            self.sets = minimise(std::mem::take(&mut self.sets));
            if self.sets.len() > MAX_CUT_SETS {
                return Err(too_many_cut_sets());
            }
            self.next = self.sets.len() + MAX_CUT_SETS;
            self.absorbing = SetTrie::default();
            for k in &self.sets {
                self.absorbing.insert(k);
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<Vec<Ids>> {
        let sets = minimise(self.sets);
        if sets.len() > MAX_CUT_SETS {
            return Err(too_many_cut_sets());
        }
        Ok(sets)
    }
}

/// Minimal cut sets of every order.
pub fn minimal_cut_sets(tree: &Tree) -> Result<Vec<CutSet>> {
    minimal_cut_sets_limited(tree, usize::MAX)
}

/// Minimal cut sets of order ≤ `max_order`, sorted by order then name.
pub fn minimal_cut_sets_limited(tree: &Tree, max_order: usize) -> Result<Vec<CutSet>> {
    minimal_cut_sets_up_to(tree, max_order).map(|l| l.sets)
}

/// Minimal cut sets up to an order, and whether the order limit left any
/// candidate out.
#[derive(Debug, Clone)]
pub struct LimitedCutSets {
    /// Sorted by order then name.
    pub sets: Vec<CutSet>,
    /// True when a cut set above the order limit was left out while they were
    /// generated. Then an analysis of `sets` covers only part of the tree: its
    /// top probability is a lower bound (#176). It can be true when the left
    /// out set would not have been minimal; the bound still holds.
    pub order_limited: bool,
}

/// [`minimal_cut_sets_limited`], saying whether the limit left anything out.
pub fn minimal_cut_sets_up_to(tree: &Tree, max_order: usize) -> Result<LimitedCutSets> {
    // Intern every event name once, in name order, so comparing the `u32` ids
    // is the same as comparing the names.
    let mut names = BTreeSet::new();
    collect_ids(&tree.root, &mut names);
    let table: Vec<Arc<str>> = names.into_iter().map(Arc::from).collect();
    let cx = Interner {
        table,
        dropped: Cell::new(false),
    };
    let sets = match eval(&tree.root, max_order, &cx)? {
        Some(v) => minimise(v),
        None => Vec::new(),
    };
    Ok(LimitedCutSets {
        sets: sets
            .into_iter()
            .map(|s| CutSet(s.iter().map(|&i| cx.table[i as usize].clone()).collect()))
            .collect(),
        order_limited: cx.dropped.get(),
    })
}

/// One sentence for a probability result whose cut sets the order limit cut
/// short (#176). OpenFTA prints the same numbers, "Exact value" included,
/// without saying so.
pub fn order_limit_note(max_order: usize) -> String {
    format!(
        "The order limit {max_order} left out larger cut sets: the values above are for the cut \
         sets up to order {max_order}, and a lower bound on the top event probability."
    )
}

struct Interner {
    table: Vec<Arc<str>>,
    /// Set when the order limit drops a candidate cut set.
    dropped: Cell<bool>,
}

impl Interner {
    fn id(&self, name: &str) -> Option<u32> {
        self.table
            .binary_search_by(|e| (**e).cmp(name))
            .ok()
            .and_then(|i| u32::try_from(i).ok())
    }
}

fn collect_ids<'a>(n: &'a Node, out: &mut BTreeSet<&'a str>) {
    use EventType::*;
    if matches!(
        n.kind,
        Basic | Undeveloped | External | Dormant | ConditionAnalysed
    ) && !n.id.is_empty()
    {
        out.insert(&n.id);
    }
    for c in &n.children {
        collect_ids(c, out);
    }
}

/// A cut set during computation: interned event ids, sorted ascending.
type Ids = Box<[u32]>;

fn eval(n: &Node, limit: usize, cx: &Interner) -> Result<Option<Vec<Ids>>> {
    use EventType::*;
    match n.kind {
        Basic | Undeveloped | External | Dormant | ConditionAnalysed => {
            if n.id.is_empty() {
                return Err(Error::Parse("primary event without an id".into()));
            }
            let id = cx
                .id(&n.id)
                .ok_or_else(|| Error::Parse("primary event id was not interned".into()))?;
            if limit == 0 {
                cx.dropped.set(true);
                return Ok(Some(vec![]));
            }
            Ok(Some(vec![Box::from([id])]))
        }
        ConditionNotAnalysed | TransferOut => Ok(None),
        TransferIn => Err(Error::Unsupported(format!(
            "transfer-in `{}` is not inlined; analyse the tree with its transfers loaded",
            n.id
        ))),
        Unknown => Err(Error::Parse("event of unknown type".into())),
        Or | Xor | Intermediate => {
            let mut kids = n.children.iter().peekable();
            let mut cond = None;
            if kids.peek().is_some_and(|c| c.kind == ConditionAnalysed) {
                cond = match kids.next() {
                    Some(c) => eval(c, limit, cx)?,
                    None => None,
                };
            }
            if kids.peek().is_some_and(|c| c.kind == ConditionNotAnalysed) {
                kids.next();
            }
            let mut acc: Option<Bounded> = None;
            for c in kids {
                if let Some(s) = eval(c, limit, cx)? {
                    acc.get_or_insert_with(Bounded::new).extend(s)?;
                }
            }
            let acc = acc.map(Bounded::finish).transpose()?;
            Ok(match (acc, cond) {
                (Some(a), Some(c)) => Some(and(&a, &c, limit, &cx.dropped)?),
                (None, c) => c,
                (a, None) => a,
            })
        }
        And | Inhibit | PriorityAnd => {
            let mut inputs = Vec::new();
            for c in &n.children {
                if let Some(s) = eval(c, limit, cx)? {
                    inputs.push(s);
                }
            }
            and_all(inputs, limit, &cx.dropped)
        }
    }
}

/// Sorted union of two sorted id slices into `buf` (cleared first).
fn union_into(x: &[u32], y: &[u32], buf: &mut Vec<u32>) {
    use std::cmp::Ordering::*;
    buf.clear();
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        match x[i].cmp(&y[j]) {
            Less => {
                buf.push(x[i]);
                i += 1;
            }
            Greater => {
                buf.push(y[j]);
                j += 1;
            }
            Equal => {
                buf.push(x[i]);
                i += 1;
                j += 1;
            }
        }
    }
    buf.extend_from_slice(&x[i..]);
    buf.extend_from_slice(&y[j..]);
}

/// Most inputs of an AND gate whose multiplication order is chosen; past it
/// they are multiplied in the order given.
const MAX_ORDERED_INPUTS: usize = 8;

/// The cut sets of an AND gate: every product of one set from each input.
///
/// The result does not depend on the order the inputs are multiplied in, but
/// the time does: inputs that share events, such as two ORs over the same
/// gates, mostly absorb each other's products (see [`and`]), so multiplied
/// together first they give a short list for the others (#191). So each step
/// multiplies the pair with the fewest products left after that absorption.
/// The order limit flag records products dropped on the way, which do depend
/// on the order, so the order is only chosen when no product can pass the
/// limit; otherwise the inputs are multiplied in the order given, as OpenFTA
/// does.
fn and_all(
    mut inputs: Vec<Vec<Ids>>,
    limit: usize,
    dropped: &Cell<bool>,
) -> Result<Option<Vec<Ids>>> {
    let longest_sum = inputs
        .iter()
        .map(|l| l.iter().map(|s| s.len()).max().unwrap_or(0))
        .fold(0usize, usize::saturating_add);
    if inputs.len() <= 2 || inputs.len() > MAX_ORDERED_INPUTS || longest_sum > limit {
        let mut inputs = inputs.into_iter();
        let Some(mut acc) = inputs.next() else {
            return Ok(None);
        };
        for s in inputs {
            acc = and(&acc, &s, limit, dropped)?;
        }
        return Ok(Some(acc));
    }
    while inputs.len() > 1 {
        let mut best = (usize::MAX, 0, 1);
        for i in 0..inputs.len() {
            for j in i + 1..inputs.len() {
                let free = |a: &[Ids], b: &[Ids]| covered(a, b).iter().filter(|&&c| !c).count();
                let products =
                    free(&inputs[i], &inputs[j]).saturating_mul(free(&inputs[j], &inputs[i]));
                if products < best.0 {
                    best = (products, i, j);
                }
            }
        }
        let (_, i, j) = best;
        let b = inputs.swap_remove(j);
        let a = inputs.swap_remove(i);
        inputs.push(and(&a, &b, limit, dropped)?);
    }
    Ok(inputs.pop())
}

/// Size of the union of two sorted id slices.
fn union_len(x: &[u32], y: &[u32]) -> usize {
    let (mut i, mut j, mut common) = (0, 0, 0);
    while i < x.len() && j < y.len() {
        match x[i].cmp(&y[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                common += 1;
                i += 1;
                j += 1;
            }
        }
    }
    x.len() + y.len() - common
}

/// For each set of `sets`, whether it contains some set of `of`.
fn covered(sets: &[Ids], of: &[Ids]) -> Vec<bool> {
    let mut trie = SetTrie::default();
    for k in of {
        trie.insert(k);
    }
    sets.iter().map(|s| trie.has_subset_of(s)).collect()
}

/// Is sorted `k` a subset of sorted `s`? (The analysis asks a [`SetTrie`].)
#[cfg(test)]
fn is_subset(k: &[u32], s: &[u32]) -> bool {
    let mut j = 0;
    for &e in k {
        while j < s.len() && s[j] < e {
            j += 1;
        }
        if j == s.len() || s[j] != e {
            return false;
        }
        j += 1;
    }
    true
}

/// Every union of a set from `a` with one from `b`, up to `limit` events;
/// `dropped` is set if a longer one is left out.
///
/// `a` is what the gate has gathered so far and `b` its next input, usually
/// the shorter list, so the rows run over `b`: the bound is checked once per
/// row, and a row (at most `a.len()` sets, itself bounded) is the most held
/// beyond it.
///
/// A set of one side that contains a set of the other is a product itself,
/// and absorbs every other product it is in, so it is kept alone and its row
/// or column is not formed: inputs that share events, such as two ORs over
/// the same gates, mostly skip their products (#191).
fn and(a: &[Ids], b: &[Ids], limit: usize, dropped: &Cell<bool>) -> Result<Vec<Ids>> {
    let a_cov = covered(a, b);
    let b_cov = covered(b, a);
    let mut out = Bounded::new();
    // A set that contains a set of the other side is itself a product (with
    // that set), and absorbs every other product it is part of: it stands for
    // its whole row or column.
    let keep = |sets: &[Ids], cov: &[bool]| -> Vec<Ids> {
        sets.iter()
            .zip(cov)
            .filter(|&(_, &c)| c)
            .map(|(s, _)| s.clone())
            .collect()
    };
    out.extend(keep(a, &a_cov))?;
    out.extend(keep(b, &b_cov))?;
    // The order limit flag still says whether any product, absorbed or not,
    // was too long, as when every product was formed.
    let longest = |sets: &[Ids]| sets.iter().map(|s| s.len()).max().unwrap_or(0);
    if !dropped.get() && longest(a).saturating_add(longest(b)) > limit {
        let too_long = a.iter().zip(&a_cov).any(|(x, &xc)| {
            b.iter()
                .zip(&b_cov)
                .any(|(y, &yc)| (xc || yc) && union_len(x, y) > limit)
        });
        if too_long {
            dropped.set(true);
        }
    }
    let a: Vec<&Ids> = a
        .iter()
        .zip(&a_cov)
        .filter(|&(_, &c)| !c)
        .map(|(s, _)| s)
        .collect();
    let b = b.iter().zip(&b_cov).filter(|&(_, &c)| !c).map(|(s, _)| s);
    let mut buf = Vec::new();
    for y in b {
        let mut row: Vec<Ids> = Vec::with_capacity(a.len());
        for x in &a {
            union_into(x, y, &mut buf);
            if buf.len() > limit {
                dropped.set(true);
            } else if !out.absorbs(&buf) {
                row.push(buf.as_slice().into());
            }
        }
        out.extend_unabsorbed(row)?;
    }
    out.finish()
}

/// Remove duplicates and supersets (absorption law), sort by order. Sets
/// hold sorted event ids. Used for cut sets and by the time analysis.
///
/// Sorted by length and duplicate-free, a kept set can only absorb strictly
/// longer sets. So each set is looked up in a [`SetTrie`] of the sets kept
/// before it, which follows only its own events: cut sets from unrelated
/// branches cost nothing (#180), and neither do the many kept sets that share
/// a first event with it but not the rest (#191).
pub(crate) fn minimise<S: AsRef<[u32]> + Ord>(mut sets: Vec<S>) -> Vec<S> {
    sets.sort_by(|a, b| {
        a.as_ref()
            .len()
            .cmp(&b.as_ref().len())
            .then_with(|| a.cmp(b))
    });
    sets.dedup();
    // The empty set is a subset of every set, and sorts first.
    if sets.first().is_some_and(|s| s.as_ref().is_empty()) {
        sets.truncate(1);
        return sets;
    }
    // Sorted by length and duplicate-free, a set can only be absorbed by a
    // shorter one, which is already in the trie when it is checked.
    let mut out: Vec<S> = Vec::with_capacity(sets.len());
    let mut kept = SetTrie::default();
    for s in sets {
        if !kept.has_subset_of(s.as_ref()) {
            kept.insert(s.as_ref());
            out.push(s);
        }
    }
    out
}

/// Sets of sorted ids in a prefix tree, which finds whether one of them is a
/// subset of a given set by following only the edges labelled with that
/// set's events (#191): no set is compared with the query one by one.
#[derive(Default)]
struct SetTrie {
    /// Node 0 is the root (the empty prefix), created on first insert.
    nodes: Vec<TrieNode>,
}

#[derive(Default)]
struct TrieNode {
    /// (event, child node), sorted by event.
    children: Vec<(u32, u32)>,
    /// A set ends here.
    end: bool,
}

impl SetTrie {
    fn insert(&mut self, set: &[u32]) {
        if self.nodes.is_empty() {
            self.nodes.push(TrieNode::default());
        }
        let mut n = 0;
        for &e in set {
            let children = &self.nodes[n].children;
            n = match children.binary_search_by_key(&e, |&(l, _)| l) {
                Ok(i) => children[i].1 as usize,
                Err(i) => {
                    let child = self.nodes.len();
                    self.nodes[n].children.insert(i, (e, child as u32));
                    self.nodes.push(TrieNode::default());
                    child
                }
            };
        }
        self.nodes[n].end = true;
    }

    /// Is some set in the trie a subset of sorted `set`?
    fn has_subset_of(&self, set: &[u32]) -> bool {
        !self.nodes.is_empty() && self.walk(0, set)
    }

    fn walk(&self, n: usize, set: &[u32]) -> bool {
        let node = &self.nodes[n];
        if node.end {
            return true;
        }
        // An edge can be followed only if its event is in `set`. Children are
        // looked up by binary search: a node may have very many.
        let mut children = node.children.as_slice();
        for (i, &e) in set.iter().enumerate() {
            match children.binary_search_by_key(&e, |&(l, _)| l) {
                Ok(c) => {
                    if self.walk(children[c].1 as usize, &set[i + 1..]) {
                        return true;
                    }
                    children = &children[c + 1..];
                }
                Err(c) => children = &children[c..],
            }
            if children.is_empty() {
                break;
            }
        }
        false
    }
}

// ---------------------------------------------------------------- probability

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TopProbability {
    /// Sum of cut-set probabilities (upper bound, accurate for small p).
    pub rare_event: f64,
    /// Min-cut upper bound: 1 - ∏(1 - P(cutset)).
    pub min_cut_upper_bound: f64,
}

pub fn cut_set_probability(cs: &CutSet, db: &PrimaryEventDb, unit_time: f64) -> Result<f64> {
    crate::model::check_unit_time(unit_time)?;
    cs.iter().try_fold(1.0, |p, id| {
        db.effective_probability(id, unit_time)
            .map(|q| p * q)
            .ok_or_else(|| Error::MissingEvent(id.to_string()))
    })
}

/// Fast bounds. For the exact value use [`probability_report`].
pub fn top_probability(cut_sets: &[CutSet], db: &PrimaryEventDb) -> Result<TopProbability> {
    let mut sum = 0.0;
    let mut survive = 1.0;
    for cs in cut_sets {
        let p = cut_set_probability(cs, db, 1.0)?;
        sum += p;
        survive *= 1.0 - p;
    }
    Ok(TopProbability {
        rare_event: sum.min(1.0),
        min_cut_upper_bound: 1.0 - survive,
    })
}

#[derive(Debug, Clone)]
pub struct ProbabilityOptions {
    /// Use only cut sets up to this order.
    pub max_order: usize,
    /// Number of terms of the inclusion–exclusion expansion (clamped to the number of cut sets).
    pub terms: usize,
    /// Unit time for failure-rate (`L`) events.
    pub unit_time: f64,
}

/// Default number of inclusion-exclusion terms: enough for the exact value on
/// trees with up to this many cut sets (cost grows as 2^n).
pub const DEFAULT_TERMS: usize = 16;

/// Most cut-set combinations [`probability_report`] sums over, over all its
/// terms. Term `k` of `n` cut sets needs `C(n, k)`; past this budget (about a
/// second) the report stops adding terms and says so in
/// [`ProbabilityReport::stopped`]. Without it, 40 cut sets and the default 16
/// terms would run for hours.
pub const MAX_COMBINATIONS: u128 = 100_000_000;

/// Why [`probability_report`] used fewer terms than were asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TermsStopped {
    /// The first term left out (1-based).
    pub term: usize,
    /// Cut-set combinations that term alone would have summed over
    /// (saturates at `u128::MAX`).
    pub combinations: u128,
}

impl TermsStopped {
    /// One sentence for a report: where it stopped, why, and what the last
    /// partial sums still tell.
    pub fn message(&self) -> String {
        let used = self.term - 1;
        let bounds = if used >= 2 {
            "the last two partial sums bound the top probability"
        } else {
            "the partial sum is an upper bound on the top probability"
        };
        format!(
            "Stopped after {used} term{}: term {} would sum over {} cut-set combinations \
             (limit {MAX_COMBINATIONS}); {bounds}. Monte Carlo gives an estimate.",
            if used == 1 { "" } else { "s" },
            self.term,
            self.combinations,
        )
    }
}

/// The note a probability result carries when it analysed its PRIORITY-AND
/// gates in order ([`PriorityAndReading::Ordered`]).
pub const PRIORITY_AND_ORDERED: &str = "PRIORITY-AND gates were analysed in order: a gate \
     occurs only when its inputs fail from left to right. Each primary event fails at the \
     constant rate that gives its probability at the unit time (a failure-rate event at its own \
     rate), and the value integrates over the failure times. OpenFTA reads PRIORITY-AND as AND, \
     and so do the cut sets, the terms and the importances.";

/// The note a probability result carries when its PRIORITY-AND gates' inputs
/// share events ([`PriorityAndReading::AsAnd`] with [`Unordered::Dependent`]).
pub const PRIORITY_AND_AS_AND: &str = "PRIORITY-AND gates were analysed as AND, as in OpenFTA: \
     their inputs share primary events (with each other or the rest of the tree) or hold a XOR \
     gate, which the ordered calculation cannot take. The value counts the inputs failing in \
     any order; Monte Carlo simulates the order.";

/// The note a probability result carries when its PRIORITY-AND gates were
/// too much work to analyse in order ([`Unordered::TooLarge`]).
pub const PRIORITY_AND_TOO_LARGE: &str = "PRIORITY-AND gates were analysed as AND, as in \
     OpenFTA: the ordered calculation would take too long for this tree. The value counts the \
     inputs failing in any order; Monte Carlo simulates the order.";

/// The note a Monte Carlo result carries when its tree has a PRIORITY-AND
/// gate ([`crate::montecarlo::MonteCarloReport::priority_and_ordered`]).
pub const PRIORITY_AND_ORDERED_MC: &str = "PRIORITY-AND gates were simulated in order: a gate \
     occurs only when its inputs fail from left to right. Each primary event fails at the \
     constant rate that gives its probability at the unit time (a failure-rate event at its own \
     rate). OpenFTA reads PRIORITY-AND as AND, and so do the cut-set counts.";

/// How a probability result read the tree's PRIORITY-AND gates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriorityAndReading {
    /// In order ([`crate::sequence`]): `top` is exact for the whole tree.
    Ordered,
    /// As AND, as OpenFTA does, because the ordered calculation could not run.
    AsAnd(Unordered),
}

impl PriorityAndReading {
    /// The note to show with the result.
    pub fn note(self) -> &'static str {
        match self {
            PriorityAndReading::Ordered => PRIORITY_AND_ORDERED,
            PriorityAndReading::AsAnd(Unordered::Dependent) => PRIORITY_AND_AS_AND,
            PriorityAndReading::AsAnd(Unordered::TooLarge) => PRIORITY_AND_TOO_LARGE,
        }
    }
}

/// The note a probability result carries when its tree has a XOR gate
/// ([`ProbabilityReport::xor_exclusive`]).
pub const XOR_EXCLUSIVE: &str = "XOR gates were analysed as exclusive OR (exactly one input \
     occurs): the exact value is for the whole tree, whatever the order limit. OpenFTA reads \
     XOR as OR, and so do the cut sets, the terms and the importances, which also count the \
     cases where more than one input occurs.";

/// The note a Monte Carlo result carries when its tree has a XOR gate
/// ([`crate::montecarlo::MonteCarloReport::xor_exclusive`]).
pub const XOR_EXCLUSIVE_MC: &str = "XOR gates were simulated as exclusive OR (exactly one input \
     occurs). OpenFTA reads XOR as OR, and so do the cut-set counts.";

/// `C(n, k)`, saturating at `u128::MAX`.
fn binomial(n: usize, k: usize) -> u128 {
    if k > n {
        return 0;
    }
    let k = k.min(n - k);
    let mut c: u128 = 1;
    for i in 0..k {
        // c * (n - i) / (i + 1) stays an integer: c is C(n, i) here.
        let (n_i, i1) = ((n - i) as u128, (i + 1) as u128);
        c = match c.checked_mul(n_i) {
            Some(m) => m / i1,
            None => return u128::MAX,
        };
    }
    c
}

impl Default for ProbabilityOptions {
    fn default() -> Self {
        Self {
            max_order: usize::MAX,
            terms: DEFAULT_TERMS,
            unit_time: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EventImportance {
    pub id: String,
    /// Sum of the probabilities of the cut sets containing the event.
    pub contribution: f64,
    /// `100 * contribution / P`, where `P` is the top probability of the
    /// cut sets (the last partial sum), as in OpenFTA. That is
    /// [`ProbabilityReport::top`] except when a XOR or PRIORITY-AND gate gave
    /// `top` its exact value, which the cut sets cannot express (#224).
    pub importance_pct: f64,
}

#[derive(Debug, Clone)]
pub struct ProbabilityReport {
    pub cut_sets: Vec<(CutSet, f64)>,
    /// Signed inclusion–exclusion terms: `+Σ P(Ci)`, `-Σ P(Ci∧Cj)`, …
    pub terms: Vec<f64>,
    /// Running sums; alternately upper and lower bounds.
    pub partial_sums: Vec<f64>,
    pub top: f64,
    /// True when all terms were used, so `top` is exact.
    pub exact: bool,
    /// Set when the [`MAX_COMBINATIONS`] budget stopped the expansion before
    /// the terms that were asked for.
    pub stopped: Option<TermsStopped>,
    /// The order limit, when it left out cut sets: every number in the report
    /// is then for the cut sets up to that order, and `top` is a lower bound
    /// on the tree's top probability even when `exact` (#176). See
    /// [`order_limit_note`].
    pub order_limited: Option<usize>,
    /// True when the tree has a XOR gate (see [`XOR_EXCLUSIVE`]). `top` is
    /// then the exact probability with XOR as exclusive OR, for the whole
    /// tree, and `exact` is true; the cut sets, `terms`, `partial_sums` and
    /// `events` still read XOR as OR, as OpenFTA does (#201).
    pub xor_exclusive: bool,
    /// `Some` when the tree has a PRIORITY-AND gate: how it was read.
    /// [`PriorityAndReading::note`] says so.
    pub priority_and: Option<PriorityAndReading>,
    pub events: Vec<EventImportance>,
}

pub fn probability_report(
    tree: &Tree,
    db: &PrimaryEventDb,
    opts: &ProbabilityOptions,
) -> Result<ProbabilityReport> {
    crate::model::check_unit_time(opts.unit_time)?;
    let LimitedCutSets {
        sets,
        order_limited,
    } = minimal_cut_sets_up_to(tree, opts.max_order)?;

    // Primary events in OpenFTA list order, then index them.
    let ids = tree.primary_event_ids();
    let probs: Vec<f64> = ids
        .iter()
        .map(|id| {
            db.effective_probability(id, opts.unit_time)
                .ok_or_else(|| Error::MissingEvent(id.clone()))
        })
        .collect::<Result<_>>()?;
    let pos: HashMap<&str, usize> = ids
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();
    let indexed: Vec<Vec<usize>> = sets
        .iter()
        .map(|s| s.iter().filter_map(|e| pos.get(e).copied()).collect())
        .collect();

    let probabilities: Vec<f64> = indexed
        .iter()
        .map(|ix| ix.iter().map(|&i| probs[i]).product())
        .collect();
    let n_sets = sets.len();
    let cut_sets: Vec<(CutSet, f64)> = sets.into_iter().zip(probabilities).collect();

    let n_terms = opts.terms.min(n_sets);
    let mut terms = Vec::new();
    let mut partial_sums = Vec::new();
    let mut top = 0.0;
    let mut counts = vec![0u32; ids.len()];
    let mut spent: u128 = 0;
    let mut stopped = None;
    for k in 1..=n_terms {
        let combinations = binomial(n_sets, k);
        // Term 1 is a plain sum over the cut sets: always affordable.
        if k > 1 && spent.saturating_add(combinations) > MAX_COMBINATIONS {
            stopped = Some(TermsStopped {
                term: k,
                combinations,
            });
            break;
        }
        spent = spent.saturating_add(combinations);
        let sum = combos(&indexed, &probs, &mut counts, 0, k, 1.0);
        let term = if k % 2 == 1 { sum } else { -sum };
        top += term;
        terms.push(term);
        partial_sums.push(top);
    }

    // A cut set cannot say "and not", so the expansion above reads XOR as OR.
    // The exact value of the tree comes from its Boolean function (#201).
    let xor_exclusive = tree.has(EventType::Xor);
    let mut exact = terms.len() == n_sets;
    // The importances divide by this one: the cut sets' own top, which reads
    // XOR as OR and PRIORITY-AND as AND like the contributions do (#224).
    let cut_set_top = top;
    if xor_exclusive {
        top = match crate::boolean::Expr::compile(tree, &ids)? {
            Some(e) => e.probability(&probs)?,
            None => 0.0,
        };
        exact = true;
    }

    let priority_and = ordered_top(tree, &ids, &probs, &mut top, &mut exact)?;

    // One pass over the cut sets, not one per event (#180). Each event still
    // adds its cut sets' probabilities in cut set order, so the sums are the
    // same as before.
    let mut contributions = vec![0.0f64; ids.len()];
    for (ix, (_, p)) in indexed.iter().zip(&cut_sets) {
        for &i in ix {
            if let Some(c) = contributions.get_mut(i) {
                *c += p;
            }
        }
    }
    let events = ids
        .iter()
        .zip(contributions)
        .map(|(id, contribution)| EventImportance {
            id: id.clone(),
            contribution,
            importance_pct: if cut_set_top > 0.0 {
                100.0 * contribution / cut_set_top
            } else {
                0.0
            },
        })
        .collect();

    Ok(ProbabilityReport {
        exact,
        stopped,
        order_limited: order_limited.then_some(opts.max_order),
        xor_exclusive,
        priority_and,
        cut_sets,
        terms,
        partial_sums,
        top,
        events,
    })
}

/// For a tree with a PRIORITY-AND: its exact value in order into `top` when
/// the gates' inputs are independent, and how the gates were read.
fn ordered_top(
    tree: &Tree,
    ids: &[String],
    probs: &[f64],
    top: &mut f64,
    exact: &mut bool,
) -> Result<Option<PriorityAndReading>> {
    if !tree.has(EventType::PriorityAnd) {
        return Ok(None);
    }
    let Some(e) = crate::boolean::Expr::compile(tree, ids)? else {
        return Ok(Some(PriorityAndReading::Ordered));
    };
    Ok(Some(
        match crate::sequence::ordered_probability(&e, probs)? {
            Ok(p) => {
                *top = p;
                *exact = true;
                PriorityAndReading::Ordered
            }
            Err(why) => PriorityAndReading::AsAnd(why),
        },
    ))
}

/// Σ over all `k`-combinations (from index `start`) of P(union of the chosen cut sets).
fn combos(
    sets: &[Vec<usize>],
    probs: &[f64],
    counts: &mut [u32],
    start: usize,
    k: usize,
    prod: f64,
) -> f64 {
    if k == 0 {
        return prod;
    }
    let mut total = 0.0;
    for i in start..=sets.len().saturating_sub(k) {
        let mut p = prod;
        for &e in &sets[i] {
            if counts[e] == 0 {
                p *= probs[e];
            }
            counts[e] += 1;
        }
        total += combos(sets, probs, counts, i + 1, k - 1, p);
        for &e in &sets[i] {
            counts[e] -= 1;
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_set_is_sorted_deduplicated_and_shares_names() {
        let a: Arc<str> = Arc::from("B");
        let cs = CutSet::new([a.clone(), Arc::from("A"), Arc::from("B"), Arc::from("C")]);
        assert_eq!(cs.len(), 3);
        assert!(!cs.is_empty());
        assert_eq!(cs.iter().collect::<Vec<_>>(), ["A", "B", "C"]);
        assert_eq!(cs.iter().next_back(), Some("C"));
        assert!(cs.contains("B") && !cs.contains("D") && !cs.contains(""));
        assert_eq!(cs.join(" "), "A B C");
        // Cloning shares the event names instead of copying them.
        let c2 = cs.clone();
        assert!(Arc::ptr_eq(&c2.0[1], &cs.0[1]));
        assert!(Arc::strong_count(&a) >= 3); // `a`, the set, the clone
    }

    #[test]
    fn cut_set_orders_and_compares_like_a_btree_set() {
        let names: [&[&str]; 5] = [&[], &["A"], &["A", "B"], &["A", "C"], &["B"]];
        for x in names {
            for y in names {
                let (bx, by): (BTreeSet<&str>, BTreeSet<&str>) =
                    (x.iter().copied().collect(), y.iter().copied().collect());
                let (cx, cy): (CutSet, CutSet) =
                    (x.iter().copied().collect(), y.iter().copied().collect());
                assert_eq!(bx.cmp(&by), cx.cmp(&cy), "{x:?} vs {y:?}");
                assert_eq!(bx.is_subset(&by), cx.is_subset(&cy), "{x:?} <= {y:?}");
            }
        }
        assert_eq!(CutSet::from(["b", "a"]), CutSet::from(["a", "b", "a"]));
        assert!(CutSet::default().is_empty());
    }

    fn singletons(range: std::ops::Range<u32>) -> Vec<Ids> {
        range.map(|i| Box::from([i]) as Ids).collect()
    }

    #[test]
    fn bounded_lists_stop_past_the_limit() {
        // An OR gathers its children's cut sets with `extend`.
        let mut b = Bounded::new();
        b.extend(singletons(0..u32::try_from(MAX_CUT_SETS).unwrap()))
            .unwrap();
        let over = b.extend(vec![Box::from([u32::MAX]) as Ids]);
        assert!(matches!(over, Err(Error::TooLarge(_))), "{over:?}");
    }

    #[test]
    fn bounded_lists_minimise_before_giving_up() {
        // Duplicates and supersets do not count: the same sets twice stay at the limit.
        let n = u32::try_from(MAX_CUT_SETS).unwrap();
        let mut b = Bounded::new();
        b.extend(singletons(0..n)).unwrap();
        b.extend(singletons(0..n)).unwrap();
        b.extend(vec![Box::from([0, 1])]).unwrap();
        assert_eq!(b.finish().unwrap().len(), MAX_CUT_SETS);
    }

    #[test]
    fn bounded_lists_minimise_only_past_the_threshold() {
        // Below the threshold nothing is minimised: duplicates stay until then,
        // so adding costs no more than a `Vec::extend`.
        let mut b = Bounded::new();
        b.extend(vec![Box::from([7])]).unwrap();
        b.extend(vec![Box::from([7])]).unwrap();
        assert_eq!(b.sets.len(), 2);
        assert_eq!(b.next, MAX_CUT_SETS);

        // Past it, the list is minimised and may grow by the limit again
        // before the next minimise: at most about three times the limit held.
        let n = u32::try_from(MAX_CUT_SETS).unwrap();
        b.extend(singletons(0..n)).unwrap();
        assert_eq!(b.sets.len(), MAX_CUT_SETS);
        assert_eq!(b.next, 2 * MAX_CUT_SETS);
    }

    #[test]
    fn binomial_is_exact_and_saturates() {
        assert_eq!(binomial(5, 0), 1);
        assert_eq!(binomial(5, 2), 10);
        assert_eq!(binomial(5, 5), 1);
        assert_eq!(binomial(3, 4), 0);
        assert_eq!(binomial(40, 16), 62_852_101_650);
        assert!(binomial(100_000, 16) > MAX_COMBINATIONS);
        assert_eq!(binomial(usize::MAX, 3), u128::MAX);
    }

    /// The definition: drop duplicates and every set with a strict subset in
    /// the list; keep the rest sorted by length, then by content.
    fn minimise_naive(sets: &[Vec<u32>]) -> Vec<Vec<u32>> {
        let mut out: Vec<Vec<u32>> = sets
            .iter()
            .filter(|s| !sets.iter().any(|k| k.len() < s.len() && is_subset(k, s)))
            .cloned()
            .collect();
        out.sort_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)));
        out.dedup();
        out
    }

    #[test]
    fn minimise_agrees_with_its_definition() {
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            u32::try_from(x % n).unwrap()
        };
        for round in 0..300 {
            // Few events, so sets overlap and absorb each other often.
            let events = 2 + u64::from(next(10));
            let count = next(40);
            let sets: Vec<Vec<u32>> = (0..count)
                .map(|_| {
                    let len = next(5);
                    let mut s: Vec<u32> = (0..len).map(|_| next(events)).collect();
                    s.sort_unstable();
                    s.dedup();
                    s
                })
                .collect();
            assert_eq!(
                minimise(sets.clone()),
                minimise_naive(&sets),
                "round {round}: {sets:?}"
            );
        }
        assert_eq!(
            minimise(vec![vec![2u32], vec![], vec![1]]),
            vec![Vec::<u32>::new()]
        );
        assert_eq!(minimise(Vec::<Vec<u32>>::new()), Vec::<Vec<u32>>::new());
    }

    fn random_sets(next: &mut impl FnMut(u64) -> u32, events: u64, count: u32) -> Vec<Ids> {
        (0..count)
            .map(|_| {
                let len = next(5);
                let mut s: Vec<u32> = (0..len).map(|_| next(events)).collect();
                s.sort_unstable();
                s.dedup();
                s.into()
            })
            .collect()
    }

    /// Every product of one set from each input, minimised, and whether one
    /// was longer than `limit`: what an AND gate is defined to give.
    fn and_naive(inputs: &[Vec<Ids>], limit: usize) -> (Vec<Vec<u32>>, bool) {
        let mut products: Vec<Vec<u32>> = vec![vec![]];
        for input in inputs {
            let mut next = Vec::new();
            for p in &products {
                for s in input {
                    let mut u = Vec::new();
                    union_into(p, s, &mut u);
                    next.push(u);
                }
            }
            products = next;
        }
        let too_long = products.iter().any(|p| p.len() > limit);
        products.retain(|p| p.len() <= limit);
        (minimise_naive(&products), too_long)
    }

    #[test]
    fn and_agrees_with_every_product() {
        // `and` skips the products that a set absorbing its whole row or
        // column makes redundant, and `and_all` picks the order: neither may
        // change the cut sets or the order limit flag.
        let mut x: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = |n: u64| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            u32::try_from(x % n).unwrap()
        };
        for round in 0..400 {
            let events = 2 + u64::from(next(10));
            let n_inputs = 2 + next(3);
            let inputs: Vec<Vec<Ids>> = (0..n_inputs)
                .map(|_| {
                    let count = next(8);
                    random_sets(&mut next, events, count)
                })
                .collect();
            let limit = match next(3) {
                0 => usize::MAX,
                _ => 1 + next(6) as usize,
            };
            // As the analysis would: each input within the limit.
            let inputs: Vec<Vec<Ids>> = inputs
                .into_iter()
                .map(|l| l.into_iter().filter(|s| s.len() <= limit).collect())
                .collect();
            let (want, want_dropped) = if limit == usize::MAX || n_inputs == 2 {
                and_naive(&inputs, limit)
            } else {
                // Multiplied in the order given, an intermediate product
                // may be dropped: the flag follows that order.
                let dropped = Cell::new(false);
                let mut acc = inputs[0].clone();
                for s in &inputs[1..] {
                    let (sets, d) = and_naive(&[acc, s.clone()], limit);
                    dropped.set(dropped.get() || d);
                    acc = sets.into_iter().map(Ids::from).collect();
                }
                (acc.iter().map(|s| s.to_vec()).collect(), dropped.get())
            };
            let dropped = Cell::new(false);
            let got: Vec<Vec<u32>> = and_all(inputs.clone(), limit, &dropped)
                .unwrap()
                .unwrap()
                .iter()
                .map(|s| s.to_vec())
                .collect();
            assert_eq!(got, want, "round {round}, limit {limit}: {inputs:?}");
            assert_eq!(
                dropped.get(),
                want_dropped,
                "round {round}, limit {limit}: {inputs:?}"
            );
        }
    }

    #[test]
    fn set_trie_finds_subsets() {
        let mut t = SetTrie::default();
        assert!(!t.has_subset_of(&[1, 2]));
        t.insert(&[2, 5]);
        t.insert(&[1, 3, 4]);
        assert!(t.has_subset_of(&[1, 2, 5]));
        assert!(t.has_subset_of(&[1, 3, 4]));
        assert!(!t.has_subset_of(&[1, 3, 5]));
        assert!(!t.has_subset_of(&[2]));
        t.insert(&[]);
        assert!(t.has_subset_of(&[]));
    }

    #[test]
    fn id_set_helpers() {
        let mut buf = Vec::new();
        union_into(&[1, 3, 5], &[2, 3, 6, 7], &mut buf);
        assert_eq!(buf, [1, 2, 3, 5, 6, 7]);
        assert!(is_subset(&[3, 5], &[1, 3, 5, 9]));
        assert!(!is_subset(&[3, 4], &[1, 3, 5, 9]));
        assert!(is_subset(&[], &[1]));
        let sets: Vec<Ids> = vec![
            Box::from([1, 2, 3]),
            Box::from([1, 2]),
            Box::from([1, 2]),
            Box::from([4]),
        ];
        let m = minimise(sets);
        assert_eq!(m, vec![Box::from([4u32]) as Ids, Box::from([1u32, 2])]);
    }
}
