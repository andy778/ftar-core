use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// Malformed `.fta` / `.ped` input.
    Parse(String),
    /// A feature of the original OpenFTA that is not ported yet.
    Unsupported(String),
    /// A primary event has no probability available.
    MissingEvent(String),
    /// File could not be read.
    Io(String),
    /// An analysis option out of range (e.g. a negative or non-finite unit time).
    InvalidInput(String),
    /// The analysis would pass one of the size limits that keep memory and
    /// time bounded (e.g. [`crate::analysis::MAX_CUT_SETS`]).
    TooLarge(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Parse(m) => write!(f, "parse error: {m}"),
            Error::Unsupported(m) => write!(f, "unsupported: {m}"),
            Error::Io(m) => write!(f, "i/o error: {m}"),
            Error::MissingEvent(id) => write!(f, "no probability for primary event `{id}`"),
            Error::InvalidInput(m) => write!(f, "invalid input: {m}"),
            Error::TooLarge(m) => write!(f, "too large: {m}"),
        }
    }
}

impl std::error::Error for Error {}
