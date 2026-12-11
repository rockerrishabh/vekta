use thiserror::Error;

use crate::model::NodeId;

/// Errors returned by `vekta-core` validation, execution, serialization, and recovery.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("unsupported command schema version {found} (supported: {supported})")]
    UnsupportedCommandSchema { found: u32, supported: u32 },

    #[error(
        "unsupported .vekta format version {found} (this version of Vekta supports up to version {max_supported})"
    )]
    UnsupportedNewerFormat { found: u32, max_supported: u32 },

    #[error("unsupported .vekta format version {found} (minimum supported: {min_supported})")]
    UnsupportedOlderFormat { found: u32, min_supported: u32 },

    #[error("revision mismatch: expected base revision {expected}, got {actual}")]
    RevisionMismatch { expected: u64, actual: u64 },

    #[error(
        "document revision {0} is exhausted: no further revision can be produced \
         (the document remains readable and saveable, but cannot be modified)"
    )]
    RevisionExhausted(u64),

    #[error(
        "recovery work budget exhausted: consumed {consumed} of {limit} deterministic \
         work units (the recovery data may be valid but exceeds the supported \
         replay budget; original files are preserved)"
    )]
    RecoveryBudgetExhausted { consumed: u64, limit: u64 },

    #[error("node {0} not found")]
    NodeNotFound(NodeId),

    #[error("node {0} is not a page")]
    NotAPage(NodeId),

    #[error("node {0} is not a rectangle")]
    NotARectangle(NodeId),

    #[error("node {0} cannot contain children")]
    NotAContainer(NodeId),

    #[error("cannot delete page {0}")]
    CannotDeletePage(NodeId),

    #[error("cannot delete the last remaining page")]
    CannotDeleteLastPage,

    #[error("node {0} is locked")]
    NodeLocked(NodeId),

    #[error("cannot reparent node {node_id} into its own subtree under {parent_id}")]
    CyclicReparent { node_id: NodeId, parent_id: NodeId },

    #[error("node {0} already exists")]
    DuplicateNodeId(NodeId),

    #[error("invalid geometry for node {node_id}: {reason}")]
    InvalidGeometry { node_id: NodeId, reason: String },

    #[error("invalid document: {0}")]
    InvalidDocument(String),

    #[error("invalid color hex string: {0}")]
    InvalidColor(String),

    #[error("transaction has no commands")]
    EmptyTransaction,

    #[error("nothing to undo")]
    NothingToUndo,

    #[error("nothing to redo")]
    NothingToRedo,

    #[error("unsupported clipboard payload: {0}")]
    UnsupportedClipboardFormat(String),

    #[error("invalid .vekta archive: {0}")]
    InvalidArchive(String),

    #[error("asset integrity mismatch for {sha256}")]
    AssetIntegrityMismatch { sha256: String },

    #[error("recovery journal error: {0}")]
    RecoveryError(String),

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("zip archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}
