//! Clean-room foundational domain types for QryBase (`qrybase-core`).
//!
//! `qb-core` intentionally has **zero** dependencies on other workspace crates
//! and zero UI toolkit dependencies.

pub mod domain;
pub mod entitlement;
pub mod error;

pub use domain::{
    DataModel, DeploymentProfile, EnvironmentKind, KeymapPreset, SafeModeLevel, StagedCellState,
};
pub use entitlement::FeatureCode;
pub use error::{ErrorCode, QbError, QbResult};
