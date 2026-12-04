use std::collections::HashMap;

/// Event/gate kinds, using the one-letter codes of the OpenFTA file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventType {
    Unknown,              // ?
    Basic,                // B
    And,                  // A
    Or,                   // O
    TransferIn,           // I
    TransferOut,          // T
    Intermediate,         // M
    Undeveloped,          // U
    Inhibit,              // H
    PriorityAnd,          // P
    Xor,                  // X
    External,             // E
    ConditionNotAnalysed, // N
    ConditionAnalysed,    // C
    Dormant,              // D
}

impl EventType {
    pub fn from_code(c: char) -> Option<Self> {
        Some(match c {
            '?' => Self::Unknown,
            'B' => Self::Basic,
            'A' => Self::And,
            'O' => Self::Or,
            'I' => Self::TransferIn,
            'T' => Self::TransferOut,
            'M' => Self::Intermediate,
            'U' => Self::Undeveloped,
            'H' => Self::Inhibit,
            'P' => Self::PriorityAnd,
            'X' => Self::Xor,
            'E' => Self::External,
            'N' => Self::ConditionNotAnalysed,
            'C' => Self::ConditionAnalysed,
            'D' => Self::Dormant,
            _ => return None,
        })
    }

    pub fn code(self) -> char {
        match self {
            Self::Unknown => '?',
            Self::Basic => 'B',
            Self::And => 'A',
            Self::Or => 'O',
            Self::TransferIn => 'I',
            Self::TransferOut => 'T',
            Self::Intermediate => 'M',
            Self::Undeveloped => 'U',
            Self::Inhibit => 'H',
            Self::PriorityAnd => 'P',
            Self::Xor => 'X',
            Self::External => 'E',
            Self::ConditionNotAnalysed => 'N',
            Self::ConditionAnalysed => 'C',
            Self::Dormant => 'D',
        }
    }

    pub fn is_gate(self) -> bool {
        matches!(
            self,
            Self::And | Self::Or | Self::Xor | Self::PriorityAnd | Self::Inhibit
        )
    }

    /// Leaf events that carry a probability in the primary event database.
    pub fn is_primary(self) -> bool {
        matches!(
            self,
            Self::Basic | Self::Undeveloped | Self::External | Self::Dormant
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub kind: EventType,
    /// Second type character in the file (dormant marker); `None` if absent.
    pub modifier: Option<char>,
    /// Event id; empty when the file says `NULL`.
    pub id: String,
    /// Description. Only stored in the tree file for intermediate events.
    pub text: String,
    pub children: Vec<Node>,
}

/// Deepest tree (counted in nodes from the top event) that ftar accepts.
///
/// Analysis, layout and drawing walk the tree recursively, so an unbounded
/// depth from a crafted file would overflow the stack and abort the process.
/// Real fault trees are a few dozen levels deep.
///
/// A tree this deep needs about 8 MiB of stack (the main thread's default on
/// Linux and macOS; the ftar binaries ask for the same on Windows). Run the
/// analyses on a thread with that much stack when embedding the library.
pub const MAX_DEPTH: usize = 1000;

impl Node {
    /// Number of nodes on the longest path from this node down to a leaf
    /// (a leaf has depth 1). Iterative, so it is safe on any input.
    pub fn depth(&self) -> usize {
        let mut max = 0;
        let mut stack = vec![(self, 1)];
        while let Some((n, d)) = stack.pop() {
            max = max.max(d);
            stack.extend(n.children.iter().map(|c| (c, d + 1)));
        }
        max
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tree {
    /// Name of the associated `.ped` database, if any.
    pub db_name: Option<String>,
    /// Free-text note attached to the tree.
    pub note: String,
    pub root: Node,
}

impl Tree {
    /// Depth-first iterator over all nodes.
    pub fn nodes(&self) -> Vec<&Node> {
        let mut out = Vec::new();
        let mut stack = vec![&self.root];
        while let Some(n) = stack.pop() {
            out.push(n);
            stack.extend(n.children.iter().rev());
        }
        out
    }

    /// Ids of the events an analysis works on (basic, undeveloped, external,
    /// dormant and analysed conditions), each once, in byte order. This is the
    /// order of OpenFTA's event list, which inserts every event at its
    /// `strcmp` position (`event_list.c`, `rec_expand_tree`), so reports and
    /// the Monte Carlo "first failure" follow it.
    /// True when the tree has a node of this kind, such as a XOR gate.
    pub fn has(&self, kind: EventType) -> bool {
        self.nodes().iter().any(|n| n.kind == kind)
    }

    pub fn primary_event_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self
            .nodes()
            .into_iter()
            .filter(|n| n.kind.is_primary() || n.kind == EventType::ConditionAnalysed)
            .map(|n| n.id.clone())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PrimaryEvent {
    pub id: String,
    pub group: String,
    pub kind: EventType,
    pub modifier: Option<char>,
    pub description: String,
    pub probability: f64,
    /// Calculation-type marker (`lambda` field in the original source); `None` if absent.
    pub lambda: Option<char>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PrimaryEventDb {
    pub events: HashMap<String, PrimaryEvent>,
}

impl PrimaryEventDb {
    /// Raw value stored in the database (a probability, or a failure rate for `lambda == 'L'`).
    pub fn probability(&self, id: &str) -> Option<f64> {
        self.events.get(id).map(|e| e.probability)
    }

    /// Probability of failure within `unit_time`. Events flagged `L` hold a
    /// failure rate and give `1 - e^(-rate * t)` (as OpenFTA does).
    pub fn effective_probability(&self, id: &str, unit_time: f64) -> Option<f64> {
        self.events.get(id).map(|e| match e.lambda {
            Some('L') => rate_probability(e.probability, unit_time),
            _ => e.probability,
        })
    }
}

/// A unit time must be finite and not negative: a negative one gives negative
/// probabilities, an infinite one NaN for a zero rate (`0 * inf`).
pub fn check_unit_time(unit_time: f64) -> crate::Result<()> {
    if unit_time.is_finite() && unit_time >= 0.0 {
        Ok(())
    } else {
        Err(crate::Error::InvalidInput(format!(
            "unit time {unit_time} must be a finite number >= 0"
        )))
    }
}

/// Probability of at least one failure within `unit_time` for a constant
/// failure `rate`: `1 - e^(-rate * t)` (as OpenFTA does).
pub fn rate_probability(rate: f64, unit_time: f64) -> f64 {
    1.0 - (-rate * unit_time).exp()
}
