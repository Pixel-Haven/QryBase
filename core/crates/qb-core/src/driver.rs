use crate::domain::DataModel;
use serde::{Deserialize, Serialize};

/// Transport abstraction injected uniformly into all network drivers (`ARCHITECTURE.md` §3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TransportSpec {
    DirectTcp {
        host: String,
        port: u16,
    },
    UnixSocket {
        path: String,
    },
    SshForward {
        local_port: u16,
        remote_host: String,
        remote_port: u16,
    },
    InProcessSsh {
        bastion_host: String,
        bastion_port: u16,
        target_host: String,
        target_port: u16,
    },
}

/// Capabilities advertised by a driver so native shells adapt menus and editors cleanly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DriverCapabilities {
    pub data_model: DataModel,
    pub supports_schemas: bool,
    pub supports_transactions: bool,
    pub supports_ddl_preview: bool,
    pub supports_explain: bool,
    pub supports_cancel: bool,
}

/// Query execution options passed from UI/session into a driver.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryRequest {
    pub sql: String,
    pub max_rows: Option<usize>,
    pub timeout_ms: Option<u64>,
}
