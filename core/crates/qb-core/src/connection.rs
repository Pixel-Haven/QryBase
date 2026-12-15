use crate::domain::{DataModel, EnvironmentKind, SafeModeLevel};
use serde::{Deserialize, Serialize};

/// Supported database engine families (Tier-1 built-in + Tier-2 plugin targets).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    Postgres,
    Mysql,
    Sqlite,
    Duckdb,
    Mssql,
    Clickhouse,
    Redis,
    Kafka,
    Mongodb,
    Cassandra,
}

impl EngineKind {
    /// Two-letter badge shown in the Welcome / Connection Manager (`DESIGN_SYSTEM.md` §2.1).
    #[must_use]
    pub const fn badge_code(self) -> &'static str {
        match self {
            Self::Postgres => "Pg",
            Self::Mysql => "My",
            Self::Sqlite => "Sq",
            Self::Duckdb => "Dk",
            Self::Mssql => "Ms",
            Self::Clickhouse => "Ch",
            Self::Redis => "Rd",
            Self::Kafka => "Kf",
            Self::Mongodb => "Mg",
            Self::Cassandra => "Cs",
        }
    }

    #[must_use]
    pub const fn data_model(self) -> DataModel {
        match self {
            Self::Redis => DataModel::KeyValue,
            Self::Kafka => DataModel::Stream,
            Self::Mongodb => DataModel::Document,
            _ => DataModel::Sql,
        }
    }

    #[must_use]
    pub const fn default_port(self) -> u16 {
        match self {
            Self::Postgres => 5432,
            Self::Mysql => 3306,
            Self::Sqlite | Self::Duckdb => 0,
            Self::Mssql => 1433,
            Self::Clickhouse => 8443,
            Self::Redis => 6379,
            Self::Kafka => 9092,
            Self::Mongodb => 27017,
            Self::Cassandra => 9042,
        }
    }
}

/// TLS verification policy (`PRD.md` §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TlsMode {
    Disable,
    #[default]
    Prefer,
    Require,
    VerifyCa,
    VerifyFull,
}

/// SSH authentication method.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshAuthKind {
    #[default]
    Agent,
    PrivateKey,
    Password,
}

/// SSH tunnel configuration (secrets live strictly in OS vault or Suite `qb1` envelopes).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SshConfig {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_kind: SshAuthKind,
    pub private_key_path: Option<String>,
    pub jump_host: Option<String>,
}

/// Per-connection AI assistant privacy policy (`PRD.md` §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiPrivacyPolicy {
    Always,
    #[default]
    Ask,
    Never,
}

/// Clean-room connection definition (never contains plaintext passwords or private keys).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionConfig {
    pub id: String,
    pub name: String,
    pub engine: EngineKind,
    pub environment: EnvironmentKind,
    pub host: String,
    pub port: u16,
    pub database: Option<String>,
    pub username: Option<String>,
    pub file_path: Option<String>,
    pub tls_mode: TlsMode,
    pub tls_ca_path: Option<String>,
    pub ssh: Option<SshConfig>,
    pub safe_mode: SafeModeLevel,
    pub ai_policy: AiPrivacyPolicy,
    pub folder: Option<String>,
    pub tags: Vec<String>,
    pub favorite: bool,
    pub secret_envelope_id: Option<String>,
    pub read_only: bool,
}
