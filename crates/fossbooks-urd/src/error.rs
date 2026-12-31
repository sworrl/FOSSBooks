use thiserror::Error;

#[derive(Debug, Error)]
pub enum UrdError {
    #[error("core error: {0}")]
    Core(#[from] fossbooks_core::CoreError),
    #[error("redb database error: {0}")]
    Redb(Box<redb::Error>),
    #[error("redb open error: {0}")]
    RedbDatabase(Box<redb::DatabaseError>),
    #[error("redb storage error: {0}")]
    RedbStorage(Box<redb::StorageError>),
    #[error("redb transaction error: {0}")]
    RedbTxn(Box<redb::TransactionError>),
    #[error("redb table error: {0}")]
    RedbTable(Box<redb::TableError>),
    #[error("redb commit error: {0}")]
    RedbCommit(Box<redb::CommitError>),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("crypto error: {0}")]
    Crypto(String),
    #[error("masterkey error: {0}")]
    MasterKey(String),
    #[error("audit chain broken at seq {seq}: {reason}")]
    AuditChainBroken { seq: u64, reason: String },
    #[error("insufficient disk space for backup: {free_bytes} free, need {min_bytes}")]
    InsufficientDiskSpace { free_bytes: u64, min_bytes: u64 },
    #[error("not found: {0}")]
    NotFound(String),
    #[error("authentication failed: {0}")]
    Auth(String),
}

impl From<redb::Error> for UrdError {
    fn from(e: redb::Error) -> Self {
        Self::Redb(Box::new(e))
    }
}

impl From<redb::DatabaseError> for UrdError {
    fn from(e: redb::DatabaseError) -> Self {
        Self::RedbDatabase(Box::new(e))
    }
}

impl From<redb::StorageError> for UrdError {
    fn from(e: redb::StorageError) -> Self {
        Self::RedbStorage(Box::new(e))
    }
}

impl From<redb::TransactionError> for UrdError {
    fn from(e: redb::TransactionError) -> Self {
        Self::RedbTxn(Box::new(e))
    }
}

impl From<redb::TableError> for UrdError {
    fn from(e: redb::TableError) -> Self {
        Self::RedbTable(Box::new(e))
    }
}

impl From<redb::CommitError> for UrdError {
    fn from(e: redb::CommitError) -> Self {
        Self::RedbCommit(Box::new(e))
    }
}
