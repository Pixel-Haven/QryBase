//! Clean-room foundational domain types for QryBase (`qrybase-core`).
//!
//! `qb-core` intentionally has **zero** dependencies on other workspace crates
//! and zero UI toolkit dependencies.

pub mod connection;
pub mod domain;
pub mod driver;
pub mod entitlement;
pub mod error;
pub mod keymap;
pub mod result;
pub mod schema;

pub use connection::{
    AiPrivacyPolicy, ConnectionConfig, EngineKind, SshAuthKind, SshConfig, TlsMode,
};
pub use domain::{
    DataModel, DeploymentProfile, EnvironmentKind, KeymapPreset, SafeModeLevel, StagedCellState,
};
pub use driver::{DriverCapabilities, QueryRequest, TransportSpec};
pub use entitlement::FeatureCode;
pub use error::{ErrorCode, QbError, QbResult};
pub use keymap::{ActionId, KeyBinding, default_tableplus_keymap};
pub use result::{CellValue, ColumnMeta, ColumnType, ColumnarResultSet, TypedColumnLane};
pub use schema::{
    ColumnInfo, DatabaseInfo, ForeignKeyInfo, FunctionInfo, IndexInfo, SchemaInfo, TableInfo,
    TableStats, ViewInfo,
};
