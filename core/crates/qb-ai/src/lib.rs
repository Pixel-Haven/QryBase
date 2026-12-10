//! BYOK AI Assistant living cleanly inside the right-hand `Details | Assistant` inspector
//! (`PRD.md` §5.1) with strict per-connection privacy boundaries (`Always` | `Ask` | `Never`).

use qb_core::{AiPrivacyPolicy, ErrorCode, QbError, QbResult, SchemaInfo};
use serde::{Deserialize, Serialize};

/// Supported BYOK & local LLM providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderKind {
    Anthropic,
    OpenAi,
    GoogleGemini,
    XAi,
    Ollama,
    OpenAiCompatible,
}

/// Provider configuration (API keys remain strictly in OS vault, never serialized to disk).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiProviderConfig {
    pub provider: AiProviderKind,
    pub model: String,
    pub base_url: String,
}

/// Consent decision evaluated before transmitting any schema metadata to an AI provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsentDecision {
    Allowed,
    RequiresUserConfirmation,
    BlockedByPolicy,
}

/// Evaluate per-connection AI privacy policy before sending schema or query context.
#[must_use]
pub fn evaluate_ai_consent(
    policy: AiPrivacyPolicy,
    user_approved_session: bool,
) -> ConsentDecision {
    match policy {
        AiPrivacyPolicy::Never => ConsentDecision::BlockedByPolicy,
        AiPrivacyPolicy::Always => ConsentDecision::Allowed,
        AiPrivacyPolicy::Ask => {
            if user_approved_session {
                ConsentDecision::Allowed
            } else {
                ConsentDecision::RequiresUserConfirmation
            }
        }
    }
}

/// Build a compact, zero-data (schema-only, zero row values) prompt context from [`SchemaInfo`].
pub fn build_schema_only_prompt(
    policy: AiPrivacyPolicy,
    user_approved: bool,
    schema: &SchemaInfo,
    question: &str,
) -> QbResult<String> {
    match evaluate_ai_consent(policy, user_approved) {
        ConsentDecision::BlockedByPolicy => {
            return Err(QbError::new(
                ErrorCode::PermissionDenied,
                "AI Assistant is disabled (policy=never) for this connection",
            ));
        }
        ConsentDecision::RequiresUserConfirmation => {
            return Err(QbError::new(
                ErrorCode::PermissionDenied,
                "explicit user confirmation is required before sharing schema metadata with AI",
            ));
        }
        ConsentDecision::Allowed => {}
    }

    let trimmed_q = question.trim();
    if trimmed_q.is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "AI question must not be empty",
        ));
    }

    const MAX_PROMPT_BYTES: usize = 64 * 1024;
    let clean_ident = |s: &str| -> String {
        s.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect()
    };

    let mut prompt = format!(
        "You are QryBase Assistant. Generate clean SQL for schema `{}`.\nTables:\n",
        clean_ident(&schema.name)
    );
    for t in &schema.tables {
        let cols: Vec<String> = t
            .columns
            .iter()
            .map(|c| {
                let pk = if c.is_primary_key { " PK" } else { "" };
                format!(
                    "{} {}{}",
                    clean_ident(&c.name),
                    clean_ident(&c.data_type),
                    pk
                )
            })
            .collect();
        let line = format!("- {} ({})\n", clean_ident(&t.name), cols.join(", "));
        if prompt.len().saturating_add(line.len()) + trimmed_q.len() + 64 > MAX_PROMPT_BYTES {
            prompt.push_str("- ... (schema truncated to 64 KiB budget)\n");
            break;
        }
        prompt.push_str(&line);
    }
    prompt.push_str("\nUser request: ");
    prompt.push_str(trimmed_q);
    Ok(prompt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_policy_never_blocks_schema_export() {
        let schema = SchemaInfo {
            name: "public".to_owned(),
            tables: vec![],
            views: vec![],
            functions: vec![],
        };
        let err = build_schema_only_prompt(AiPrivacyPolicy::Never, true, &schema, "count users")
            .unwrap_err();
        assert_eq!(err.code(), ErrorCode::PermissionDenied);

        let ok =
            build_schema_only_prompt(AiPrivacyPolicy::Ask, true, &schema, "count users").unwrap();
        assert!(ok.contains("count users"));
    }
}
