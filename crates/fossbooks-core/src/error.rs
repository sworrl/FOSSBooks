use thiserror::Error;

#[derive(Debug, Error)]
pub enum CoreError {
    #[error("invalid money format: {0}")]
    InvalidMoney(String),
    #[error("money arithmetic overflow")]
    MoneyOverflow,
    #[error("unbalanced journal entry: debits {debits} != credits {credits}")]
    UnbalancedEntry { debits: i64, credits: i64 },
    #[error("empty journal entry")]
    EmptyPosting,
    #[error("unknown unit of measure: {0}")]
    UnknownUom(String),
    #[error("incompatible UOM conversion between {from} and {to}")]
    IncompatibleUom { from: String, to: String },
    #[error("validation error: {0}")]
    Validation(String),
}
