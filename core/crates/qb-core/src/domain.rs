use serde::{Deserialize, Serialize};

/// Supported database data models exposed uniformly across native shells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DataModel {
    Sql,
    KeyValue,
    Document,
    Stream,
}

/// Connection environment driving dynamic workspace chrome colors (`DESIGN_SYSTEM.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvironmentKind {
    Local,
    Staging,
    Production,
}

/// Safe Mode write-guardrail level (`PRD.md` §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafeModeLevel {
    Off,
    Alert,
    Guarded,
}

/// Staged grid diff state consumed by native grid views (edits never auto-commit).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StagedCellState {
    Clean,
    Modified,
    Deleted,
    Inserted,
}

/// Default keybinding presets (`DESIGN_SYSTEM.md` §3 — TablePlus ships as default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeymapPreset {
    #[default]
    TablePlus,
    SequelAce,
    DBeaver,
    DataGrip,
}

/// Cloud deployment profile (`CLOUD_AND_SYNC_SPEC.md` §1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeploymentProfile {
    Saas,
    Selfhosted,
}
