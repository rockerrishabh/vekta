pub mod clipboard;
pub mod command;
pub mod error;
pub mod format;
pub mod math;
pub mod model;
pub mod ops;
pub mod session;
pub mod shape;
pub(crate) mod shape_ops;

pub use clipboard::{
    CLIPBOARD_FORMAT, ClipboardItem, DUPLICATE_OFFSET_PAGE_UNITS, VektaClipboardPayload,
    build_duplicate_commands, build_paste_commands, copy_selection_to_clipboard,
    parse_clipboard_payload, remap_subtree_fresh_ids,
};
pub use command::{
    COMMAND_SCHEMA_VERSION, EditorCommand, MIN_RECT_SIZE, Transaction, TransactionSummary,
};
pub use error::CoreError;
pub use format::{
    AssetManifestEntry, HistoryEntry, MAX_ASSET_BYTES, MAX_MANIFEST_BYTES,
    MAX_RECOVERY_BUNDLE_BYTES, MAX_RECOVERY_COMMANDS_PER_TRANSACTION, MAX_RECOVERY_COMMANDS_TOTAL,
    MAX_RECOVERY_HISTORY_ENTRIES, MAX_RECOVERY_INVERSE_ACTIONS, MAX_RECOVERY_JOURNAL_BYTES,
    MAX_RECOVERY_RECORDS, MAX_RECOVERY_SNAPSHOT_BYTES, MAX_RECOVERY_WORK_UNITS, MAX_SCENE_BYTES,
    MAX_TOTAL_ARCHIVE_BYTES, MIN_SUPPORTED_VEKTA_FORMAT_VERSION, ParsedRecoveryJournal,
    RecoveryRecord, RecoveryRecordKind, RecoverySnapshot, RecoveryWorkMeter, VEKTA_FORMAT_VERSION,
    VektaManifest, VektaPackage, migrate_scene_value, parse_recovery_journal,
    parse_recovery_journal_bytes_checked, parse_recovery_journal_checked,
    parse_recovery_snapshot_bytes, read_vekta_archive, sha256_hex, validate_recovery_records,
    validate_v4_appearance_keys, write_vekta_archive, write_vekta_archive_json,
};
pub use model::{
    CURRENT_DOCUMENT_SCHEMA_VERSION, DEFAULT_CORNER_RADIUS, DEFAULT_OPACITY_ALPHA, DEFAULT_STROKE,
    Document, DocumentId, FrameNode, GroupNode, Guide, GuideAxis, MAX_DOCUMENT_GUIDES,
    MAX_DOCUMENT_NODES, MAX_GEOMETRY_MAGNITUDE, MAX_HIERARCHY_DEPTH, Node, NodeId, PageNode,
    PageSurface, RectNode, RgbaColor, TransactionId,
};
pub use ops::{
    AlignOption, DistributeAxis, SnapGuideLine, SnapOutcome, build_group_selection_commands,
    build_inspector_transform_commands, build_ungroup_selection_commands,
};
pub use session::{
    CommittedMutation, DegradedEligibility, DegradedRecoveryReason, EditorSession, EditorViewState,
    LayerItemView, PageSummaryView, SelectedNodeView, SelectedRectView,
};
pub use shape::{EllipseNode, PolygonNode, StarNode, StrokeCap, StrokeJoin, StrokeSpec};
