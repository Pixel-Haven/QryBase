use serde::{Deserialize, Serialize};

/// Canonical entitlement feature codes verified from `qrybase-entitlement+jwt` (`PRD.md` §5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeatureCode {
    CompareSync,
    DataRewind,
    QueryInsights,
    ResultCharts,
    EncryptedExport,
    EnvVarReferences,
    LinkedFolders,
    TeamCatalog,
    IcloudSync,
    ServiceSync,
    TeamLibrary,
    SharedLinks,
}

impl FeatureCode {
    /// Complete list of all 12 entitlement-gated feature codes.
    pub const ALL: [Self; 12] = [
        Self::CompareSync,
        Self::DataRewind,
        Self::QueryInsights,
        Self::ResultCharts,
        Self::EncryptedExport,
        Self::EnvVarReferences,
        Self::LinkedFolders,
        Self::TeamCatalog,
        Self::IcloudSync,
        Self::ServiceSync,
        Self::TeamLibrary,
        Self::SharedLinks,
    ];

    /// Canonical wire string representation matching `core/openapi/v2.openapi.json`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CompareSync => "compare_sync",
            Self::DataRewind => "data_rewind",
            Self::QueryInsights => "query_insights",
            Self::ResultCharts => "result_charts",
            Self::EncryptedExport => "encrypted_export",
            Self::EnvVarReferences => "env_var_references",
            Self::LinkedFolders => "linked_folders",
            Self::TeamCatalog => "team_catalog",
            Self::IcloudSync => "icloud_sync",
            Self::ServiceSync => "service_sync",
            Self::TeamLibrary => "team_library",
            Self::SharedLinks => "shared_links",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_codes_roundtrip_snake_case() {
        assert_eq!(FeatureCode::ALL.len(), 12);
        for code in FeatureCode::ALL {
            let serialized = serde_json::to_string(&code).unwrap();
            assert_eq!(serialized, format!("\"{}\"", code.as_str()));
            let deserialized: FeatureCode = serde_json::from_str(&serialized).unwrap();
            assert_eq!(deserialized, code);
        }
    }
}
