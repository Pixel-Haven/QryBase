//! BYOK & OAuth AI Assistant living cleanly inside the right-hand `Details | Assistant` inspector
//! (`PRD.md` §5.1) with strict per-connection privacy boundaries (`Always` | `Ask` | `Never`).
//!
//! Supported authentication modes:
//! - **Claude (Anthropic):** API key only (`x-api-key`). OAuth/subscription login is intentionally
//!   disallowed to comply with Anthropic policy and prevent account bans.
//! - **OpenAI:** API key (`sk-...`) OR official "Sign in with ChatGPT" OAuth 2.0 PKCE (`auth.openai.com`).
//! - **Google Gemini:** Google AI Studio API key (`x-goog-api-key`, free tier available) OR official
//!   Google OAuth 2.0 PKCE (`accounts.google.com` / Google Cloud project).
//! - **Ollama (Local):** Free local models with zero API key required.
//! - **OpenAI-Compatible:** OpenRouter, Groq, DeepSeek, LM Studio, vLLM, or custom HTTPS/loopback endpoints.

use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aws_lc_rs::constant_time::verify_slices_are_equal;
use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use qb_core::{AiPrivacyPolicy, ErrorCode, QbError, QbResult, SchemaInfo};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// Supported BYOK, OAuth, & local LLM providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AiProviderKind {
    #[serde(rename = "anthropic", alias = "claude")]
    Anthropic,
    #[serde(rename = "openai", alias = "open_ai")]
    OpenAi,
    #[serde(rename = "gemini", alias = "google_gemini")]
    GoogleGemini,
    #[serde(rename = "cloudflare", alias = "cloudflare_workers_ai")]
    CloudflareWorkersAi,
    #[serde(rename = "xai", alias = "x_ai")]
    XAi,
    #[serde(rename = "ollama")]
    Ollama,
    #[serde(rename = "openai_compatible", alias = "open_ai_compatible")]
    OpenAiCompatible,
}

impl AiProviderKind {
    /// Default canonical base URL for this provider.
    #[must_use]
    pub const fn default_base_url(self) -> &'static str {
        match self {
            Self::Anthropic => "https://api.anthropic.com",
            Self::OpenAi => "https://api.openai.com",
            Self::GoogleGemini => "https://generativelanguage.googleapis.com",
            Self::CloudflareWorkersAi => "https://api.cloudflare.com/client/v4",
            Self::XAi => "https://api.x.ai/v1",
            Self::Ollama => "http://127.0.0.1:11434",
            Self::OpenAiCompatible => "https://openrouter.ai/api/v1",
        }
    }

    /// Default fast/capable model ID for this provider.
    #[must_use]
    pub const fn default_model(self) -> &'static str {
        match self {
            Self::Anthropic => "claude-sonnet-4-6",
            Self::OpenAi => "gpt-4.1-mini",
            Self::GoogleGemini => "gemini-2.5-flash",
            Self::CloudflareWorkersAi => "@cf/qwen/qwen2.5-coder-32b-instruct",
            Self::XAi => "grok-3-mini",
            Self::Ollama => "qwen2.5-coder:7b",
            Self::OpenAiCompatible => "openai/gpt-4.1-mini",
        }
    }

    /// Whether this provider supports sanctioned browser OAuth 2.0 PKCE login.
    /// Anthropic is strictly API-key-only to avoid account suspension.
    #[must_use]
    pub const fn supports_oauth(self) -> bool {
        matches!(self, Self::OpenAi | Self::GoogleGemini)
    }
}

/// Authentication mechanism for an AI provider request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AiAuthMode {
    #[default]
    #[serde(rename = "api_key")]
    ApiKey,
    #[serde(rename = "oauth_bearer", alias = "o_auth_bearer")]
    OAuthBearer,
    #[serde(rename = "none")]
    None,
}

/// Provider configuration (API keys & OAuth tokens remain strictly in OS vault, never serialized to disk).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiProviderConfig {
    pub provider: AiProviderKind,
    pub model: String,
    pub base_url: String,
    #[serde(default)]
    pub auth_mode: AiAuthMode,
    #[serde(default)]
    pub google_project_id: Option<String>,
}

/// Consent decision evaluated before transmitting any schema metadata to an AI provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConsentDecision {
    Allowed,
    RequiresUserConfirmation,
    BlockedByPolicy,
}

/// Completion request executed by [`complete_prompt`]. Secrets are zeroized on drop and redacted from `Debug`.
#[derive(Clone, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct AiCompleteRequest {
    #[zeroize(skip)]
    pub provider: AiProviderKind,
    #[zeroize(skip)]
    pub auth_mode: AiAuthMode,
    #[zeroize(skip)]
    pub model: String,
    #[zeroize(skip)]
    pub base_url: Option<String>,
    pub credential: String,
    #[zeroize(skip)]
    pub google_project_id: Option<String>,
    #[zeroize(skip)]
    #[serde(default)]
    pub cloudflare_account_id: Option<String>,
    #[zeroize(skip)]
    pub privacy_policy: AiPrivacyPolicy,
    #[zeroize(skip)]
    pub user_approved_session: bool,
    #[zeroize(skip)]
    pub dialect: String,
    #[zeroize(skip)]
    pub schema: Option<SchemaInfo>,
    #[zeroize(skip)]
    pub current_sql: Option<String>,
    #[zeroize(skip)]
    pub question: String,
}

impl std::fmt::Debug for AiCompleteRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiCompleteRequest")
            .field("provider", &self.provider)
            .field("auth_mode", &self.auth_mode)
            .field("model", &self.model)
            .field("base_url", &self.base_url)
            .field("credential", &"[REDACTED]")
            .field("dialect", &self.dialect)
            .finish()
    }
}

/// Structured AI assistant response returned to native clients.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiCompleteResponse {
    pub provider: AiProviderKind,
    pub model: String,
    pub text: String,
    pub extracted_sql: Option<String>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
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
    build_dialect_schema_prompt(
        policy,
        user_approved,
        "postgres",
        Some(schema),
        None,
        question,
    )
}

/// Build a dialect-aware, zero-row-data prompt including optional active SQL text.
pub fn build_dialect_schema_prompt(
    policy: AiPrivacyPolicy,
    user_approved: bool,
    dialect: &str,
    schema: Option<&SchemaInfo>,
    current_sql: Option<&str>,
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

    const MAX_PROMPT_BYTES: usize = 48 * 1024;
    let clean_ident = |s: &str| -> String {
        s.chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect()
    };

    let clean_dialect = if dialect.trim().is_empty() {
        "postgres".to_owned()
    } else {
        clean_ident(dialect.trim())
    };

    let mut prompt = format!(
        "Target engine/dialect: {clean_dialect}.\nNo row values are shared—only table metadata.\n"
    );

    if let Some(sc) = schema {
        prompt.push_str(&format!(
            "Active schema: `{}`\nTables:\n",
            clean_ident(&sc.name)
        ));
        for t in &sc.tables {
            let cols: Vec<String> = t
                .columns
                .iter()
                .map(|c| {
                    let pk = if c.is_primary_key { " PK" } else { "" };
                    let nn = if !c.nullable && !c.is_primary_key {
                        " NOT NULL"
                    } else {
                        ""
                    };
                    format!(
                        "{} {}{}{}",
                        clean_ident(&c.name),
                        clean_ident(&c.data_type),
                        pk,
                        nn
                    )
                })
                .collect();
            let mut line = format!("- {} ({})", clean_ident(&t.name), cols.join(", "));
            if !t.foreign_keys.is_empty() {
                let fks: Vec<String> = t
                    .foreign_keys
                    .iter()
                    .map(|fk| {
                        format!(
                            "{}->{}.{}",
                            clean_ident(&fk.column),
                            clean_ident(&fk.ref_table),
                            clean_ident(&fk.ref_column)
                        )
                    })
                    .collect();
                line.push_str(&format!(" [FK: {}]", fks.join(", ")));
            }
            line.push('\n');
            if prompt.len().saturating_add(line.len()) + trimmed_q.len() + 256 > MAX_PROMPT_BYTES {
                prompt.push_str("- ... (schema truncated to 48 KiB budget)\n");
                break;
            }
            prompt.push_str(&line);
        }
        if !sc.views.is_empty() {
            let names: Vec<String> = sc.views.iter().map(|v| clean_ident(&v.name)).collect();
            let line = format!("Views: {}\n", names.join(", "));
            if prompt.len().saturating_add(line.len()) + trimmed_q.len() + 256 <= MAX_PROMPT_BYTES {
                prompt.push_str(&line);
            }
        }
    }

    if let Some(sql) = current_sql {
        let trimmed_sql = sql.trim();
        if !trimmed_sql.is_empty() {
            let clipped: String = trimmed_sql.chars().take(4000).collect();
            prompt.push_str("\nCurrent editor query:\n```");
            prompt.push_str(&clean_dialect);
            prompt.push('\n');
            prompt.push_str(&clipped);
            prompt.push_str("\n```\n");
        }
    }

    prompt.push_str("\nUser request: ");
    prompt.push_str(trimmed_q);
    Ok(prompt)
}

fn system_instructions(dialect: &str) -> String {
    let lang = match dialect.trim().to_ascii_lowercase().as_str() {
        "redis" | "valkey" => "Redis CLI commands (fenced in ```redis)",
        "mongodb" | "mongo" | "elasticsearch" | "dynamodb" | "json" => {
            "MongoDB/Elasticsearch/JSON query (fenced in ```json)"
        }
        _ => "clean, safe SQL for the target dialect (fenced in ```sql)",
    };
    format!(
        "You are QryBase Assistant inside a native database workbench. \
         Respond concisely with {lang}. Prefer read-only SELECT queries unless the user explicitly \
         asks for a write or DDL migration, and add a brief 1-2 sentence explanation below the code block."
    )
}

/// Extract the first fenced code block (`sql`, `redis`, `json`, or unlabeled) from an AI reply.
#[must_use]
pub fn extract_code_block(markdown: &str) -> Option<String> {
    let mut rest = markdown;
    while let Some(start) = rest.find("```") {
        let after_ticks = &rest[start + 3..];
        let nl = after_ticks.find('\n')?;
        let body_start = &after_ticks[nl + 1..];
        if let Some(end) = body_start.find("```") {
            let code = body_start[..end].trim();
            if !code.is_empty() {
                return Some(code.to_owned());
            }
            rest = &body_start[end + 3..];
        } else {
            break;
        }
    }
    None
}

fn is_loopback_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    h == "localhost" || h == "127.0.0.1" || h == "::1" || h == "[::1]"
}

fn validate_provider_base_url(raw: &str, allow_http_loopback: bool) -> QbResult<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.contains('\\') || trimmed.bytes().any(|b| b.is_ascii_control())
    {
        return Err(QbError::new(
            ErrorCode::InvalidOrigin,
            "AI provider base URL is empty or invalid",
        ));
    }
    let parsed = Url::parse(trimmed).map_err(|e| {
        QbError::new(
            ErrorCode::InvalidOrigin,
            format!("invalid AI provider base URL: {e}"),
        )
    })?;
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.fragment().is_some() {
        return Err(QbError::new(
            ErrorCode::InvalidOrigin,
            "AI provider base URL must not contain credentials or fragment",
        ));
    }
    let host = parsed.host_str().unwrap_or("");
    if host.is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidOrigin,
            "AI provider base URL must include a hostname",
        ));
    }
    match parsed.scheme() {
        "https" => {}
        "http" if allow_http_loopback && is_loopback_host(host) => {}
        _ => {
            return Err(QbError::new(
                ErrorCode::InvalidOrigin,
                "AI provider base URL must use https:// (or http://localhost / 127.0.0.1 for local models)",
            ));
        }
    }
    Ok(trimmed.to_owned())
}

fn build_http_client(timeout_secs: u64) -> QbResult<reqwest::Client> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    reqwest::Client::builder()
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent("QryBase/0.1")
        .build()
        .map_err(|e| {
            QbError::new(
                ErrorCode::TransportFailed,
                format!("HTTP client init failed: {e}"),
            )
        })
}

fn extract_api_error_message(status: reqwest::StatusCode, body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        if let Some(msg) = v.pointer("/errors/0/message").and_then(Value::as_str) {
            return format!("HTTP {}: {msg}", status.as_u16());
        }
        if let Some(msg) = v.pointer("/error/message").and_then(Value::as_str) {
            return format!("HTTP {}: {msg}", status.as_u16());
        }
        if let Some(msg) = v.get("message").and_then(Value::as_str) {
            return format!("HTTP {}: {msg}", status.as_u16());
        }
        if let Some(msg) = v.get("error").and_then(Value::as_str) {
            return format!("HTTP {}: {msg}", status.as_u16());
        }
    }
    let snippet: String = body.trim().chars().take(240).collect();
    if snippet.is_empty() {
        format!("HTTP {}", status.as_u16())
    } else {
        format!("HTTP {}: {snippet}", status.as_u16())
    }
}

/// Execute an AI assistant completion request against Claude, OpenAI, Google Gemini, Ollama, or OpenAI-compatible APIs.
pub async fn complete_prompt(req: &AiCompleteRequest) -> QbResult<AiCompleteResponse> {
    if req.provider == AiProviderKind::Anthropic && req.auth_mode == AiAuthMode::OAuthBearer {
        return Err(QbError::new(
            ErrorCode::PermissionDenied,
            "Anthropic does not permit OAuth/subscription login in third-party apps. Please use an Anthropic API key.",
        ));
    }

    let user_prompt = build_dialect_schema_prompt(
        req.privacy_policy,
        req.user_approved_session,
        &req.dialect,
        req.schema.as_ref(),
        req.current_sql.as_deref(),
        &req.question,
    )?;
    let sys_prompt = system_instructions(&req.dialect);
    let model = if req.model.trim().is_empty() {
        req.provider.default_model().to_owned()
    } else {
        req.model.trim().to_owned()
    };
    let raw_base = req
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| req.provider.default_base_url());
    let base_url = validate_provider_base_url(raw_base, true)?;
    let cred = req.credential.trim();

    if req.provider != AiProviderKind::Ollama
        && req.provider != AiProviderKind::OpenAiCompatible
        && cred.is_empty()
    {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            "Missing API key or sign-in token. Open AI Settings to configure this provider.",
        ));
    }

    let http = build_http_client(60)?;

    match req.provider {
        AiProviderKind::Anthropic => {
            let endpoint = if base_url.ends_with("/v1") {
                format!("{base_url}/messages")
            } else {
                format!("{base_url}/v1/messages")
            };
            let payload = json!({
                "model": model,
                "max_tokens": 1024,
                "system": sys_prompt,
                "messages": [
                    { "role": "user", "content": user_prompt }
                ]
            });
            let resp = http
                .post(&endpoint)
                .header("x-api-key", cred)
                .header("anthropic-version", "2023-06-01")
                .json(&payload)
                .send()
                .await
                .map_err(|e| {
                    QbError::new(
                        ErrorCode::TransportFailed,
                        format!("Claude request failed: {e}"),
                    )
                })?;
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(QbError::new(
                    if status.as_u16() == 401 || status.as_u16() == 403 {
                        ErrorCode::AuthenticationFailed
                    } else {
                        ErrorCode::TransportFailed
                    },
                    format!("Claude error: {}", extract_api_error_message(status, &body)),
                ));
            }
            let parsed: Value = serde_json::from_str(&body).map_err(|e| {
                QbError::new(
                    ErrorCode::TransportFailed,
                    format!("invalid Claude JSON: {e}"),
                )
            })?;
            let text = parsed
                .get("content")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| item.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default()
                .trim()
                .to_owned();
            if text.is_empty() {
                return Err(QbError::new(
                    ErrorCode::TransportFailed,
                    "Claude returned an empty response",
                ));
            }
            let extracted_sql = extract_code_block(&text);
            Ok(AiCompleteResponse {
                provider: req.provider,
                model,
                text,
                extracted_sql,
                input_tokens: parsed
                    .pointer("/usage/input_tokens")
                    .and_then(Value::as_u64),
                output_tokens: parsed
                    .pointer("/usage/output_tokens")
                    .and_then(Value::as_u64),
            })
        }

        AiProviderKind::OpenAi => {
            // OpenAI Responses API supports BOTH `sk-...` API keys AND official "Sign in with ChatGPT" OAuth tokens.
            let endpoint = if base_url.ends_with("/v1") {
                format!("{base_url}/responses")
            } else {
                format!("{base_url}/v1/responses")
            };
            let payload = json!({
                "model": model,
                "instructions": sys_prompt,
                "input": user_prompt,
                "max_output_tokens": 1024
            });
            let resp = http
                .post(&endpoint)
                .bearer_auth(cred)
                .json(&payload)
                .send()
                .await
                .map_err(|e| {
                    QbError::new(
                        ErrorCode::TransportFailed,
                        format!("OpenAI request failed: {e}"),
                    )
                })?;
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(QbError::new(
                    if status.as_u16() == 401 || status.as_u16() == 403 {
                        ErrorCode::AuthenticationFailed
                    } else {
                        ErrorCode::TransportFailed
                    },
                    format!("OpenAI error: {}", extract_api_error_message(status, &body)),
                ));
            }
            let parsed: Value = serde_json::from_str(&body).map_err(|e| {
                QbError::new(
                    ErrorCode::TransportFailed,
                    format!("invalid OpenAI JSON: {e}"),
                )
            })?;
            let text = extract_openai_text(&parsed);
            if text.is_empty() {
                return Err(QbError::new(
                    ErrorCode::TransportFailed,
                    "OpenAI returned an empty response",
                ));
            }
            let extracted_sql = extract_code_block(&text);
            Ok(AiCompleteResponse {
                provider: req.provider,
                model,
                text,
                extracted_sql,
                input_tokens: parsed
                    .pointer("/usage/input_tokens")
                    .or_else(|| parsed.pointer("/usage/prompt_tokens"))
                    .and_then(Value::as_u64),
                output_tokens: parsed
                    .pointer("/usage/output_tokens")
                    .or_else(|| parsed.pointer("/usage/completion_tokens"))
                    .and_then(Value::as_u64),
            })
        }

        AiProviderKind::GoogleGemini => {
            if model.contains('/') || model.contains('?') || model.contains('#') {
                return Err(QbError::new(
                    ErrorCode::InvalidArgument,
                    "invalid Gemini model name",
                ));
            }
            let endpoint = format!("{base_url}/v1beta/models/{model}:generateContent");
            let payload = json!({
                "systemInstruction": {
                    "parts": [{ "text": sys_prompt }]
                },
                "contents": [
                    {
                        "role": "user",
                        "parts": [{ "text": user_prompt }]
                    }
                ],
                "generationConfig": {
                    "maxOutputTokens": 1024
                }
            });
            let mut builder = http.post(&endpoint).json(&payload);
            match req.auth_mode {
                AiAuthMode::OAuthBearer => {
                    builder = builder.bearer_auth(cred);
                    if let Some(proj) = req
                        .google_project_id
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        builder = builder.header("x-goog-user-project", proj);
                    }
                }
                AiAuthMode::ApiKey | AiAuthMode::None => {
                    builder = builder.header("x-goog-api-key", cred);
                }
            }
            let resp = builder.send().await.map_err(|e| {
                QbError::new(
                    ErrorCode::TransportFailed,
                    format!("Gemini request failed: {e}"),
                )
            })?;
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(QbError::new(
                    if status.as_u16() == 401 || status.as_u16() == 403 {
                        ErrorCode::AuthenticationFailed
                    } else {
                        ErrorCode::TransportFailed
                    },
                    format!("Gemini error: {}", extract_api_error_message(status, &body)),
                ));
            }
            let parsed: Value = serde_json::from_str(&body).map_err(|e| {
                QbError::new(
                    ErrorCode::TransportFailed,
                    format!("invalid Gemini JSON: {e}"),
                )
            })?;
            let text = parsed
                .pointer("/candidates/0/content/parts")
                .and_then(Value::as_array)
                .map(|parts| {
                    parts
                        .iter()
                        .filter_map(|p| p.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default()
                .trim()
                .to_owned();
            if text.is_empty() {
                return Err(QbError::new(
                    ErrorCode::TransportFailed,
                    "Gemini returned an empty response",
                ));
            }
            let extracted_sql = extract_code_block(&text);
            Ok(AiCompleteResponse {
                provider: req.provider,
                model,
                text,
                extracted_sql,
                input_tokens: parsed
                    .pointer("/usageMetadata/promptTokenCount")
                    .and_then(Value::as_u64),
                output_tokens: parsed
                    .pointer("/usageMetadata/candidatesTokenCount")
                    .and_then(Value::as_u64),
            })
        }

        AiProviderKind::Ollama => {
            let endpoint = format!("{base_url}/api/chat");
            let payload = json!({
                "model": model,
                "stream": false,
                "messages": [
                    { "role": "system", "content": sys_prompt },
                    { "role": "user", "content": user_prompt }
                ]
            });
            let resp = http
                .post(&endpoint)
                .json(&payload)
                .send()
                .await
                .map_err(|e| {
                    QbError::new(
                        ErrorCode::TransportFailed,
                        format!(
                            "Ollama request failed (is `ollama serve` running at {base_url}?): {e}"
                        ),
                    )
                })?;
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(QbError::new(
                    ErrorCode::TransportFailed,
                    format!("Ollama error: {}", extract_api_error_message(status, &body)),
                ));
            }
            let parsed: Value = serde_json::from_str(&body).map_err(|e| {
                QbError::new(
                    ErrorCode::TransportFailed,
                    format!("invalid Ollama JSON: {e}"),
                )
            })?;
            let text = parsed
                .pointer("/message/content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_owned();
            if text.is_empty() {
                return Err(QbError::new(
                    ErrorCode::TransportFailed,
                    "Ollama returned an empty response",
                ));
            }
            let extracted_sql = extract_code_block(&text);
            Ok(AiCompleteResponse {
                provider: req.provider,
                model,
                text,
                extracted_sql,
                input_tokens: parsed.get("prompt_eval_count").and_then(Value::as_u64),
                output_tokens: parsed.get("eval_count").and_then(Value::as_u64),
            })
        }

        AiProviderKind::CloudflareWorkersAi
        | AiProviderKind::XAi
        | AiProviderKind::OpenAiCompatible => {
            let endpoint = if req.provider == AiProviderKind::CloudflareWorkersAi {
                if base_url.ends_with("/chat/completions") {
                    base_url
                } else if base_url.ends_with("/ai/v1") || base_url.contains("/workers-ai/v1") {
                    format!("{base_url}/chat/completions")
                } else {
                    let acct = req
                        .cloudflare_account_id
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .ok_or_else(|| {
                            QbError::new(
                                ErrorCode::InvalidArgument,
                                "Cloudflare Account ID is required for Workers AI (configure it in AI Settings).",
                            )
                        })?;
                    if !acct
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                    {
                        return Err(QbError::new(
                            ErrorCode::InvalidArgument,
                            "Cloudflare Account ID contains invalid characters",
                        ));
                    }
                    format!("{base_url}/accounts/{acct}/ai/v1/chat/completions")
                }
            } else if base_url.ends_with("/chat/completions") {
                base_url
            } else {
                format!("{base_url}/chat/completions")
            };
            let payload = json!({
                "model": model,
                "max_tokens": 1024,
                "messages": [
                    { "role": "system", "content": sys_prompt },
                    { "role": "user", "content": user_prompt }
                ]
            });
            let mut builder = http.post(&endpoint).json(&payload);
            if !cred.is_empty() {
                builder = builder.bearer_auth(cred);
            }
            let resp = builder.send().await.map_err(|e| {
                QbError::new(
                    ErrorCode::TransportFailed,
                    format!("Provider request failed: {e}"),
                )
            })?;
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            if !status.is_success() {
                return Err(QbError::new(
                    if status.as_u16() == 401 || status.as_u16() == 403 {
                        ErrorCode::AuthenticationFailed
                    } else {
                        ErrorCode::TransportFailed
                    },
                    format!(
                        "Provider error: {}",
                        extract_api_error_message(status, &body)
                    ),
                ));
            }
            let parsed: Value = serde_json::from_str(&body).map_err(|e| {
                QbError::new(
                    ErrorCode::TransportFailed,
                    format!("invalid provider JSON: {e}"),
                )
            })?;
            let text = extract_openai_text(&parsed);
            if text.is_empty() {
                return Err(QbError::new(
                    ErrorCode::TransportFailed,
                    "Provider returned an empty response",
                ));
            }
            let extracted_sql = extract_code_block(&text);
            Ok(AiCompleteResponse {
                provider: req.provider,
                model,
                text,
                extracted_sql,
                input_tokens: parsed
                    .pointer("/usage/prompt_tokens")
                    .and_then(Value::as_u64),
                output_tokens: parsed
                    .pointer("/usage/completion_tokens")
                    .and_then(Value::as_u64),
            })
        }
    }
}

fn extract_openai_text(parsed: &Value) -> String {
    if let Some(s) = parsed.get("output_text").and_then(Value::as_str)
        && !s.trim().is_empty()
    {
        return s.trim().to_owned();
    }
    if let Some(output) = parsed.get("output").and_then(Value::as_array) {
        let mut chunks = Vec::new();
        for item in output {
            if let Some(content) = item.get("content").and_then(Value::as_array) {
                for part in content {
                    if let Some(t) = part.get("text").and_then(Value::as_str) {
                        chunks.push(t);
                    }
                }
            }
        }
        let joined = chunks.join("\n").trim().to_owned();
        if !joined.is_empty() {
            return joined;
        }
    }
    parsed
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned()
}

// =============================================================================
// Official Sanctioned OAuth 2.0 PKCE S256 (OpenAI Sign in with ChatGPT & Google)
// =============================================================================

/// OAuth endpoints for a supported AI provider.
#[derive(Debug, Clone)]
pub struct AiOAuthEndpoints {
    pub authorize_url: String,
    pub token_url: String,
    pub scope: String,
    pub resource: Option<String>,
    pub extra_authorize_params: Vec<(String, String)>,
}

/// Return official OAuth 2.0 PKCE endpoints for supported providers (`OpenAi`, `GoogleGemini`).
/// Explicitly rejects `Anthropic` so QryBase never triggers Claude subscription bans.
pub fn oauth_endpoints_for(provider: AiProviderKind) -> QbResult<AiOAuthEndpoints> {
    match provider {
        AiProviderKind::OpenAi => Ok(AiOAuthEndpoints {
            authorize_url: "https://auth.openai.com/api/accounts/authorize".to_owned(),
            token_url: "https://auth.openai.com/api/accounts/oauth/token".to_owned(),
            scope: "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct"
                .to_owned(),
            resource: Some("https://api.openai.com/v1".to_owned()),
            extra_authorize_params: vec![],
        }),
        AiProviderKind::GoogleGemini => Ok(AiOAuthEndpoints {
            authorize_url: "https://accounts.google.com/o/oauth2/v2/auth".to_owned(),
            token_url: "https://oauth2.googleapis.com/token".to_owned(),
            scope: "openid email https://www.googleapis.com/auth/generative-language.retriever https://www.googleapis.com/auth/cloud-platform"
                .to_owned(),
            resource: None,
            extra_authorize_params: vec![
                ("access_type".to_owned(), "offline".to_owned()),
                ("prompt".to_owned(), "consent".to_owned()),
            ],
        }),
        AiProviderKind::Anthropic => Err(QbError::new(
            ErrorCode::PermissionDenied,
            "Claude/Anthropic does not allow OAuth or subscription login in third-party apps. Use an Anthropic API key instead.",
        )),
        _ => Err(QbError::new(
            ErrorCode::UnsupportedFeature,
            "OAuth browser sign-in is only available for OpenAI and Google Gemini",
        )),
    }
}

/// Active local loopback OAuth 2.0 PKCE login session.
pub struct AiOAuthLoopbackFlow {
    pub provider: AiProviderKind,
    pub authorize_url: String,
    pub redirect_uri: String,
    token_url: String,
    client_id: String,
    client_secret: Option<String>,
    state: String,
    code_verifier: String,
    listener: TcpListener,
}

impl Drop for AiOAuthLoopbackFlow {
    fn drop(&mut self) {
        self.state.zeroize();
        self.code_verifier.zeroize();
        if let Some(ref mut s) = self.client_secret {
            s.zeroize();
        }
    }
}

impl std::fmt::Debug for AiOAuthLoopbackFlow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiOAuthLoopbackFlow")
            .field("provider", &self.provider)
            .field("redirect_uri", &self.redirect_uri)
            .field("state", &"[REDACTED]")
            .field("code_verifier", &"[REDACTED]")
            .finish()
    }
}

/// OAuth token bundle returned after completing PKCE callback or refresh.
#[derive(Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub struct AiOAuthTokenResult {
    pub access_token: String,
    pub refresh_token: Option<String>,
    #[zeroize(skip)]
    pub expires_at_unix: Option<u64>,
    #[zeroize(skip)]
    pub email: Option<String>,
}

impl std::fmt::Debug for AiOAuthTokenResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiOAuthTokenResult")
            .field("access_token", &"[REDACTED]")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("expires_at_unix", &self.expires_at_unix)
            .field("email", &self.email)
            .finish()
    }
}

/// Start a local loopback OAuth 2.0 PKCE (`S256`) listener on `127.0.0.1:0` and build the authorize URL.
pub async fn start_oauth_loopback(
    provider: AiProviderKind,
    client_id: &str,
    client_secret: Option<&str>,
    endpoints_override: Option<AiOAuthEndpoints>,
) -> QbResult<AiOAuthLoopbackFlow> {
    let cid = client_id.trim();
    if cid.is_empty()
        || cid
            .bytes()
            .any(|b| b.is_ascii_control() || b.is_ascii_whitespace())
    {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "OAuth Client ID is required before signing in (configure it in AI Settings).",
        ));
    }
    let endpoints = match endpoints_override {
        Some(ep) => ep,
        None => oauth_endpoints_for(provider)?,
    };

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| {
        QbError::new(
            ErrorCode::TransportFailed,
            format!("bind loopback callback failed: {e}"),
        )
    })?;
    let port = listener
        .local_addr()
        .map_err(|e| {
            QbError::new(
                ErrorCode::TransportFailed,
                format!("local_addr failed: {e}"),
            )
        })?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/oauth/callback");

    let mut verifier_bytes = [0u8; 48];
    let mut state_bytes = [0u8; 24];
    aws_lc_rs::rand::fill(&mut verifier_bytes)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "CSPRNG failure"))?;
    aws_lc_rs::rand::fill(&mut state_bytes)
        .map_err(|_| QbError::new(ErrorCode::CryptoFailed, "CSPRNG failure"))?;
    let code_verifier = URL_SAFE_NO_PAD.encode(verifier_bytes);
    verifier_bytes.zeroize();
    let state = URL_SAFE_NO_PAD.encode(state_bytes);
    state_bytes.zeroize();
    let challenge = URL_SAFE_NO_PAD.encode(digest(&SHA256, code_verifier.as_bytes()).as_ref());

    let mut auth_url = Url::parse(&endpoints.authorize_url).map_err(|e| {
        QbError::new(
            ErrorCode::InvalidOrigin,
            format!("invalid authorize URL: {e}"),
        )
    })?;
    {
        let mut qp = auth_url.query_pairs_mut();
        qp.append_pair("response_type", "code");
        qp.append_pair("client_id", cid);
        qp.append_pair("redirect_uri", &redirect_uri);
        qp.append_pair("scope", &endpoints.scope);
        qp.append_pair("state", &state);
        qp.append_pair("code_challenge", &challenge);
        qp.append_pair("code_challenge_method", "S256");
        if let Some(ref res) = endpoints.resource {
            qp.append_pair("resource", res);
        }
        for (k, v) in &endpoints.extra_authorize_params {
            qp.append_pair(k, v);
        }
    }

    Ok(AiOAuthLoopbackFlow {
        provider,
        authorize_url: auth_url.to_string(),
        redirect_uri,
        token_url: endpoints.token_url,
        client_id: cid.to_owned(),
        client_secret: client_secret
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        state,
        code_verifier,
        listener,
    })
}

impl AiOAuthLoopbackFlow {
    /// Wait for the browser redirect callback on `127.0.0.1` and exchange the authorization code for tokens.
    pub async fn wait_and_exchange(self, timeout_secs: u64) -> QbResult<AiOAuthTokenResult> {
        let wait_dur = Duration::from_secs(timeout_secs.clamp(5, 300));
        let (mut stream, _) = tokio::time::timeout(wait_dur, self.listener.accept())
            .await
            .map_err(|_| {
                QbError::new(
                    ErrorCode::TransportFailed,
                    "OAuth sign-in timed out waiting for browser callback",
                )
            })?
            .map_err(|e| {
                QbError::new(
                    ErrorCode::TransportFailed,
                    format!("callback accept failed: {e}"),
                )
            })?;

        let mut buf = vec![0u8; 8192];
        let n = tokio::time::timeout(Duration::from_secs(10), stream.read(&mut buf))
            .await
            .map_err(|_| {
                QbError::new(
                    ErrorCode::TransportFailed,
                    "timed out reading browser callback request",
                )
            })?
            .map_err(|e| {
                QbError::new(
                    ErrorCode::TransportFailed,
                    format!("callback read failed: {e}"),
                )
            })?;
        let req_text = String::from_utf8_lossy(&buf[..n]);
        let request_line = req_text.lines().next().unwrap_or("");
        let target = request_line.split_whitespace().nth(1).unwrap_or("/");
        let full_url = Url::parse(&format!("http://127.0.0.1{target}")).map_err(|_| {
            QbError::new(
                ErrorCode::AuthenticationFailed,
                "malformed OAuth callback URL",
            )
        })?;
        let params: HashMap<String, String> = full_url.query_pairs().into_owned().collect();

        if let Some(err_code) = params.get("error") {
            let desc = params.get("error_description").cloned().unwrap_or_default();
            let _ = write_callback_html(
                &mut stream,
                400,
                "Sign-in cancelled",
                "You can close this tab and return to QryBase.",
            )
            .await;
            return Err(QbError::new(
                ErrorCode::AuthenticationFailed,
                format!("OAuth sign-in declined ({err_code}): {desc}"),
            ));
        }

        let got_state = params.get("state").map(String::as_str).unwrap_or("");
        if verify_slices_are_equal(got_state.as_bytes(), self.state.as_bytes()).is_err() {
            let _ = write_callback_html(
                &mut stream,
                400,
                "Invalid sign-in state",
                "Please close this tab and try signing in again from QryBase.",
            )
            .await;
            return Err(QbError::new(
                ErrorCode::AuthenticationFailed,
                "OAuth callback CSRF state mismatch",
            ));
        }

        let code = params
            .get("code")
            .map(String::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                QbError::new(
                    ErrorCode::AuthenticationFailed,
                    "missing OAuth authorization code",
                )
            })?;

        let token_res = exchange_code_for_token(
            &self.token_url,
            &self.client_id,
            self.client_secret.as_deref(),
            code,
            &self.redirect_uri,
            &self.code_verifier,
        )
        .await;

        match token_res {
            Ok(tok) => {
                let _ = write_callback_html(
                    &mut stream,
                    200,
                    "Signed in to QryBase",
                    "You can close this tab and return to QryBase.",
                )
                .await;
                Ok(tok)
            }
            Err(e) => {
                let _ = write_callback_html(
                    &mut stream,
                    502,
                    "Token exchange failed",
                    "Please close this tab and check your OAuth configuration in QryBase.",
                )
                .await;
                Err(e)
            }
        }
    }
}

async fn write_callback_html(
    stream: &mut tokio::net::TcpStream,
    status: u16,
    title: &str,
    message: &str,
) -> std::io::Result<()> {
    let body = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>{title}</title>\
         <style>body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;\
         background:#1E1E1E;color:#E5E5E5;font-family:-apple-system,BlinkMacSystemFont,sans-serif;}}\
         .card{{background:#222;border:1px solid #333;border-radius:12px;padding:28px 32px;text-align:center;max-width:380px;}}\
         h1{{margin:0 0 8px;font-size:20px;color:#F5F5F5;}}p{{margin:0;font-size:14px;color:#8E8E8E;}}</style>\
         </head><body><div class=\"card\"><h1>{title}</h1><p>{message}</p></div></body></html>"
    );
    let reason = if status == 200 { "OK" } else { "Error" };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes()).await?;
    stream.shutdown().await
}

async fn exchange_code_for_token(
    token_url: &str,
    client_id: &str,
    client_secret: Option<&str>,
    code: &str,
    redirect_uri: &str,
    code_verifier: &str,
) -> QbResult<AiOAuthTokenResult> {
    let http = build_http_client(30)?;
    let mut form: Vec<(&str, &str)> = vec![
        ("grant_type", "authorization_code"),
        ("client_id", client_id),
        ("code", code),
        ("redirect_uri", redirect_uri),
        ("code_verifier", code_verifier),
    ];
    if let Some(secret) = client_secret {
        form.push(("client_secret", secret));
    }
    let resp = http.post(token_url).form(&form).send().await.map_err(|e| {
        QbError::new(
            ErrorCode::TransportFailed,
            format!("token exchange failed: {e}"),
        )
    })?;
    parse_oauth_token_response(resp).await
}

/// Refresh an expired OAuth 2.0 access token using a stored refresh token.
pub async fn refresh_oauth_token(
    provider: AiProviderKind,
    client_id: &str,
    client_secret: Option<&str>,
    refresh_token: &str,
    token_url_override: Option<&str>,
) -> QbResult<AiOAuthTokenResult> {
    let token_url = match token_url_override {
        Some(u) => validate_provider_base_url(u, true)?,
        None => oauth_endpoints_for(provider)?.token_url,
    };
    let cid = client_id.trim();
    let rtok = refresh_token.trim();
    if cid.is_empty() || rtok.is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "OAuth client_id and refresh_token are required to refresh",
        ));
    }
    let http = build_http_client(30)?;
    let mut form: Vec<(&str, &str)> = vec![
        ("grant_type", "refresh_token"),
        ("client_id", cid),
        ("refresh_token", rtok),
    ];
    if let Some(secret) = client_secret.map(str::trim).filter(|s| !s.is_empty()) {
        form.push(("client_secret", secret));
    }
    let resp = http
        .post(&token_url)
        .form(&form)
        .send()
        .await
        .map_err(|e| {
            QbError::new(
                ErrorCode::TransportFailed,
                format!("token refresh failed: {e}"),
            )
        })?;
    parse_oauth_token_response(resp).await
}

async fn parse_oauth_token_response(resp: reqwest::Response) -> QbResult<AiOAuthTokenResult> {
    let status = resp.status();
    let body = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(QbError::new(
            ErrorCode::AuthenticationFailed,
            format!(
                "OAuth token error: {}",
                extract_api_error_message(status, &body)
            ),
        ));
    }
    let parsed: Value = serde_json::from_str(&body).map_err(|e| {
        QbError::new(
            ErrorCode::TransportFailed,
            format!("invalid OAuth token JSON: {e}"),
        )
    })?;
    let access_token = parsed
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            QbError::new(
                ErrorCode::AuthenticationFailed,
                "OAuth response missing access_token",
            )
        })?
        .to_owned();
    let refresh_token = parsed
        .get("refresh_token")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let expires_at_unix = parsed
        .get("expires_in")
        .and_then(Value::as_u64)
        .map(|secs| {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            now.saturating_add(secs)
        });
    let email = parsed
        .get("id_token")
        .and_then(Value::as_str)
        .and_then(extract_email_from_jwt_payload);

    Ok(AiOAuthTokenResult {
        access_token,
        refresh_token,
        expires_at_unix,
        email,
    })
}

fn extract_email_from_jwt_payload(jwt: &str) -> Option<String> {
    let payload_b64 = jwt.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload_b64).ok()?;
    let val: Value = serde_json::from_slice(&bytes).ok()?;
    val.get("email")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn spawn_mock_json_server(status_line: &'static str, body: String) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .ok()
            .unwrap_or_else(|| std::process::abort());
        let addr = listener
            .local_addr()
            .ok()
            .unwrap_or_else(|| std::process::abort());
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 8192];
                let _ = sock.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });
        format!("http://127.0.0.1:{}", addr.port())
    }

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

    #[test]
    fn extracts_sql_from_fenced_blocks() {
        let reply =
            "Here is the query:\n```sql\nSELECT count(*) FROM users;\n```\nCounts all users.";
        assert_eq!(
            extract_code_block(reply).as_deref(),
            Some("SELECT count(*) FROM users;")
        );
    }

    #[tokio::test]
    async fn claude_oauth_is_strictly_blocked_while_api_key_works() {
        let blocked_req = AiCompleteRequest {
            provider: AiProviderKind::Anthropic,
            auth_mode: AiAuthMode::OAuthBearer,
            model: "claude-sonnet-4-6".to_owned(),
            base_url: None,
            credential: "tok".to_owned(),
            google_project_id: None,
            cloudflare_account_id: None,
            privacy_policy: AiPrivacyPolicy::Always,
            user_approved_session: true,
            dialect: "postgres".to_owned(),
            schema: None,
            current_sql: None,
            question: "list tables".to_owned(),
        };
        let err = complete_prompt(&blocked_req).await.unwrap_err();
        assert_eq!(err.code(), ErrorCode::PermissionDenied);
        assert!(oauth_endpoints_for(AiProviderKind::Anthropic).is_err());

        let base = spawn_mock_json_server(
            "200 OK",
            json!({
                "content": [{ "type": "text", "text": "```sql\nSELECT 1;\n```\nPing." }],
                "usage": { "input_tokens": 12, "output_tokens": 8 }
            })
            .to_string(),
        )
        .await;
        let ok_req = AiCompleteRequest {
            provider: AiProviderKind::Anthropic,
            auth_mode: AiAuthMode::ApiKey,
            model: "claude-sonnet-4-6".to_owned(),
            base_url: Some(base),
            credential: "sk-ant-test".to_owned(),
            google_project_id: None,
            cloudflare_account_id: None,
            privacy_policy: AiPrivacyPolicy::Always,
            user_approved_session: true,
            dialect: "postgres".to_owned(),
            schema: None,
            current_sql: None,
            question: "ping".to_owned(),
        };
        let res = complete_prompt(&ok_req).await.ok();
        assert!(res.is_some());
        if let Some(r) = res {
            assert_eq!(r.extracted_sql.as_deref(), Some("SELECT 1;"));
            assert_eq!(r.input_tokens, Some(12));
        }
    }

    #[tokio::test]
    async fn openai_responses_and_gemini_oauth_and_ollama_work() {
        let oai_base = spawn_mock_json_server(
            "200 OK",
            json!({
                "output_text": "```sql\nSELECT id FROM orders LIMIT 5;\n```",
                "usage": { "input_tokens": 20, "output_tokens": 11 }
            })
            .to_string(),
        )
        .await;
        let oai_res = complete_prompt(&AiCompleteRequest {
            provider: AiProviderKind::OpenAi,
            auth_mode: AiAuthMode::OAuthBearer,
            model: "gpt-4.1-mini".to_owned(),
            base_url: Some(oai_base),
            credential: "oauth-chatgpt-token".to_owned(),
            google_project_id: None,
            cloudflare_account_id: None,
            privacy_policy: AiPrivacyPolicy::Always,
            user_approved_session: true,
            dialect: "postgres".to_owned(),
            schema: None,
            current_sql: None,
            question: "recent orders".to_owned(),
        })
        .await
        .ok();
        assert_eq!(
            oai_res.and_then(|r| r.extracted_sql).as_deref(),
            Some("SELECT id FROM orders LIMIT 5;")
        );

        let gem_base = spawn_mock_json_server(
            "200 OK",
            json!({
                "candidates": [{ "content": { "parts": [{ "text": "```sql\nSELECT now();\n```" }] } }],
                "usageMetadata": { "promptTokenCount": 14, "candidatesTokenCount": 7 }
            })
            .to_string(),
        )
        .await;
        let gem_res = complete_prompt(&AiCompleteRequest {
            provider: AiProviderKind::GoogleGemini,
            auth_mode: AiAuthMode::OAuthBearer,
            model: "gemini-2.5-flash".to_owned(),
            base_url: Some(gem_base),
            credential: "google-oauth-token".to_owned(),
            google_project_id: Some("my-gcp-project".to_owned()),
            cloudflare_account_id: None,
            privacy_policy: AiPrivacyPolicy::Always,
            user_approved_session: true,
            dialect: "postgres".to_owned(),
            schema: None,
            current_sql: None,
            question: "current time".to_owned(),
        })
        .await
        .ok();
        assert_eq!(
            gem_res.and_then(|r| r.extracted_sql).as_deref(),
            Some("SELECT now();")
        );

        let ollama_base = spawn_mock_json_server(
            "200 OK",
            json!({
                "message": { "role": "assistant", "content": "```sql\nSELECT 42;\n```" }
            })
            .to_string(),
        )
        .await;
        let ollama_res = complete_prompt(&AiCompleteRequest {
            provider: AiProviderKind::Ollama,
            auth_mode: AiAuthMode::None,
            model: "qwen2.5-coder:7b".to_owned(),
            base_url: Some(ollama_base),
            credential: String::new(),
            google_project_id: None,
            cloudflare_account_id: None,
            privacy_policy: AiPrivacyPolicy::Always,
            user_approved_session: true,
            dialect: "sqlite".to_owned(),
            schema: None,
            current_sql: None,
            question: "answer".to_owned(),
        })
        .await
        .ok();
        assert_eq!(
            ollama_res.and_then(|r| r.extracted_sql).as_deref(),
            Some("SELECT 42;")
        );

        let cf_base = spawn_mock_json_server(
            "200 OK",
            json!({
                "choices": [{ "message": { "role": "assistant", "content": "```sql\nSELECT count(*) FROM invoices;\n```" } }],
                "usage": { "prompt_tokens": 18, "completion_tokens": 9 }
            })
            .to_string(),
        )
        .await;
        let cf_res = complete_prompt(&AiCompleteRequest {
            provider: AiProviderKind::CloudflareWorkersAi,
            auth_mode: AiAuthMode::ApiKey,
            model: "@cf/qwen/qwen2.5-coder-32b-instruct".to_owned(),
            base_url: Some(cf_base),
            credential: "cf-test-token".to_owned(),
            google_project_id: None,
            cloudflare_account_id: Some("5768b5ec2604b920a7a522f44cbf0b56".to_owned()),
            privacy_policy: AiPrivacyPolicy::Always,
            user_approved_session: true,
            dialect: "postgres".to_owned(),
            schema: None,
            current_sql: None,
            question: "count invoices".to_owned(),
        })
        .await
        .ok();
        assert_eq!(
            cf_res.and_then(|r| r.extracted_sql).as_deref(),
            Some("SELECT count(*) FROM invoices;")
        );
    }

    #[tokio::test]
    async fn loopback_oauth_pkce_exchanges_code_and_extracts_email() {
        let payload_b64 = URL_SAFE_NO_PAD.encode(br#"{"email":"builder@pixelhaven.dev"}"#);
        let fake_id_token = format!("eyJhbGciOiJub25lIn0.{payload_b64}.sig");
        let token_base = spawn_mock_json_server(
            "200 OK",
            json!({
                "access_token": "at_live_123",
                "refresh_token": "rt_live_456",
                "expires_in": 3600,
                "id_token": fake_id_token
            })
            .to_string(),
        )
        .await;

        let flow = start_oauth_loopback(
            AiProviderKind::OpenAi,
            "oaiapp_test123",
            None,
            Some(AiOAuthEndpoints {
                authorize_url: "https://auth.openai.com/api/accounts/authorize".to_owned(),
                token_url: format!("{token_base}/token"),
                scope: "openid email".to_owned(),
                resource: Some("https://api.openai.com/v1".to_owned()),
                extra_authorize_params: vec![],
            }),
        )
        .await
        .ok()
        .unwrap_or_else(|| std::process::abort());

        let parsed_auth = Url::parse(&flow.authorize_url)
            .ok()
            .unwrap_or_else(|| std::process::abort());
        let state_param = parsed_auth
            .query_pairs()
            .find(|(k, _)| k == "state")
            .map(|(_, v)| v.into_owned())
            .unwrap_or_default();
        let cb_url = format!(
            "{}?code=authcode_xyz&state={state_param}",
            flow.redirect_uri
        );

        let cb_task = tokio::spawn(async move {
            let client = build_http_client(10).ok();
            if let Some(c) = client {
                let _ = c.get(&cb_url).send().await;
            }
        });

        let tok = flow.wait_and_exchange(15).await.ok();
        let _ = cb_task.await;
        assert!(tok.is_some());
        if let Some(t) = tok {
            assert_eq!(t.access_token, "at_live_123");
            assert_eq!(t.refresh_token.as_deref(), Some("rt_live_456"));
            assert_eq!(t.email.as_deref(), Some("builder@pixelhaven.dev"));
        }
    }
}
