//! Clean-room Apache Kafka connection importers for:
//! - Redpanda Console YAML (`console.yaml`) & `rpk` profiles (`rpk.yaml`, single or multi-profile)
//! - Lenses.io connection exports (YAML & JSON, single or array, CLI/API schema)
//! - Standard Kafka `client.properties` (Confluent Cloud, AWS MSK, Aiven, Strimzi, Apache Kafka)
//!
//! Security invariant (`AGENTS.md` §6): passwords from imported files are NEVER serialized
//! into `ConnectionConfig` JSON; `had_password` signals the UI to prompt or let the user enter
//! the secret into their OS Keychain.

use qb_core::{
    AiPrivacyPolicy, ConnectionConfig, EngineKind, EnvironmentKind, ErrorCode, QbError, QbResult,
    SafeModeLevel, TlsMode,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use uuid::Uuid;

/// Parsed Apache Kafka connection enriched with SASL mechanism & source format metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedKafkaConnection {
    pub config: ConnectionConfig,
    /// Normalized SASL mechanism (`"none"`, `"PLAIN"`, `"SCRAM-SHA-256"`, `"SCRAM-SHA-512"`).
    pub sasl_mechanism: String,
    /// Detected importer format (`"redpanda"`, `"lenses"`, `"properties"`).
    pub source_format: String,
    /// True if the source file carried a password (omitted from plaintext output by design).
    pub had_password: bool,
}

#[derive(Debug, Default)]
struct RawKafkaProfile {
    name: Option<String>,
    brokers: Vec<String>,
    tls_enabled: Option<bool>,
    tls_insecure: bool,
    tls_ca_path: Option<String>,
    tls_verify_hostname: Option<bool>,
    sasl_enabled: Option<bool>,
    sasl_mechanism: Option<String>,
    username: Option<String>,
    had_password: bool,
    security_protocol: Option<String>,
    jaas_config: Option<String>,
}

/// Import one or more Kafka connections from Redpanda YAML (`console.yaml` / `rpk`),
/// Lenses.io YAML/JSON, or standard Kafka `client.properties`.
///
/// `format_hint` may be `"auto"`, `"redpanda"`, `"lenses"`, or `"properties"`.
pub fn import_kafka_config(
    raw: &str,
    format_hint: &str,
    default_name: Option<&str>,
) -> QbResult<Vec<ImportedKafkaConnection>> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "Kafka configuration input is empty",
        ));
    }

    let hint = format_hint.trim().to_ascii_lowercase();
    let detected = match hint.as_str() {
        "redpanda" | "rpk" => "redpanda",
        "lenses" | "lenses.io" | "lensesio" => "lenses",
        "properties" | "props" | "client.properties" | "kafka" => "properties",
        "" | "auto" => detect_kafka_format(trimmed),
        other => {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                format!(
                    "unsupported Kafka import format '{other}' (expected auto|redpanda|lenses|properties)"
                ),
            ));
        }
    };

    let (profiles, source_label) = match detected {
        "properties" => (vec![parse_client_properties(trimmed)?], "properties"),
        "lenses" => (parse_lenses_config(trimmed)?, "lenses"),
        "redpanda" => (parse_redpanda_yaml(trimmed)?, "redpanda"),
        _ => (parse_redpanda_yaml(trimmed)?, "redpanda"),
    };

    let mut results = Vec::new();
    for raw_prof in profiles {
        if let Some(built) = finalize_profile(raw_prof, source_label, default_name)? {
            results.push(built);
        }
    }

    if results.is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            format!(
                "no Kafka brokers found in {source_label} configuration (expected bootstrap.servers, brokers, or kafkaBootstrapServers)"
            ),
        ));
    }

    Ok(results)
}

fn detect_kafka_format(raw: &str) -> &'static str {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        return "lenses";
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("kafkabootstrapservers")
        || lower.contains("templatename:")
        || lower.contains("sasljaasconfig:")
    {
        return "lenses";
    }
    if lower.contains("bootstrap.servers")
        || lower.contains("security.protocol")
        || lower.contains("sasl.jaas.config")
    {
        return "properties";
    }
    "redpanda"
}

fn normalize_sasl_mechanism(raw: Option<&str>) -> String {
    match raw
        .map(str::trim)
        .unwrap_or("")
        .to_ascii_uppercase()
        .as_str()
    {
        "" | "NONE" | "NOAUTH" | "OAUTHBEARER" => "none".to_owned(),
        "PLAIN" => "PLAIN".to_owned(),
        "SCRAM-SHA-256" | "SCRAM_SHA_256" | "SCRAM256" => "SCRAM-SHA-256".to_owned(),
        "SCRAM-SHA-512" | "SCRAM_SHA_512" | "SCRAM512" => "SCRAM-SHA-512".to_owned(),
        _ => "PLAIN".to_owned(),
    }
}

fn unquote_scalar(raw: &str) -> String {
    let t = raw.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\\\", "\\")
    } else {
        t.to_owned()
    }
}

fn parse_bool_scalar(raw: &str) -> Option<bool> {
    match unquote_scalar(raw).to_ascii_lowercase().as_str() {
        "true" | "yes" | "1" | "on" => Some(true),
        "false" | "no" | "0" | "off" => Some(false),
        _ => None,
    }
}

fn strip_yaml_inline_comment(val: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    let bytes = val.as_bytes();
    for i in 0..bytes.len() {
        let b = bytes[i];
        if b == b'\'' && !in_double {
            in_single = !in_single;
        } else if b == b'"' && !in_single && (i == 0 || bytes[i - 1] != b'\\') {
            in_double = !in_double;
        } else if b == b'#'
            && !in_single
            && !in_double
            && (i == 0 || bytes[i - 1].is_ascii_whitespace())
        {
            return val[..i].trim();
        }
    }
    val.trim()
}

fn parse_inline_list_or_csv(raw: &str) -> Vec<String> {
    let cleaned = raw.trim();
    let inner = cleaned
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(cleaned);
    inner
        .split(',')
        .map(unquote_scalar)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Extract `username="..."` and detect `password="..."` from a Java JAAS login module string.
fn parse_jaas_credentials(jaas: &str) -> (Option<String>, bool, Option<&'static str>) {
    let user = extract_jaas_attr(jaas, "username");
    let has_pw = extract_jaas_attr(jaas, "password").is_some_and(|p| !p.is_empty());
    let inferred_mech = if jaas.to_ascii_lowercase().contains("scramloginmodule") {
        Some("SCRAM-SHA-256")
    } else if jaas.to_ascii_lowercase().contains("plainloginmodule") {
        Some("PLAIN")
    } else {
        None
    };
    (user, has_pw, inferred_mech)
}

fn extract_jaas_attr(jaas: &str, attr: &str) -> Option<String> {
    let lower = jaas.to_ascii_lowercase();
    let needle = format!("{attr}=");
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find(&needle) {
        let idx = search_from + rel;
        let boundary_ok = idx == 0
            || !jaas.as_bytes()[idx - 1].is_ascii_alphanumeric()
                && jaas.as_bytes()[idx - 1] != b'_';
        let after = idx + needle.len();
        if !boundary_ok {
            search_from = after;
            continue;
        }
        let rest = jaas[after..].trim_start();
        if let Some(q) = rest.chars().next()
            && (q == '"' || q == '\'')
        {
            let mut out = String::new();
            let mut chars = rest[1..].chars();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    if let Some(next) = chars.next() {
                        out.push(next);
                    }
                } else if c == q {
                    return Some(out);
                } else {
                    out.push(c);
                }
            }
            return Some(out);
        }
        let token = rest
            .split(|c: char| c.is_whitespace() || c == ';')
            .next()
            .unwrap_or("")
            .trim();
        if !token.is_empty() {
            return Some(token.to_owned());
        }
        search_from = after;
    }
    None
}

/// Parse standard Apache Kafka `client.properties` (Confluent Cloud, AWS MSK, Aiven, Strimzi).
fn parse_client_properties(raw: &str) -> QbResult<RawKafkaProfile> {
    let mut props: BTreeMap<String, String> = BTreeMap::new();
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with('!') {
            continue;
        }
        let split = t.split_once('=').or_else(|| t.split_once(':'));
        if let Some((k, v)) = split {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_owned();
            if !key.is_empty() {
                props.insert(key, val);
            }
        }
    }

    let mut prof = RawKafkaProfile::default();
    if let Some(bs) = props.get("bootstrap.servers") {
        prof.brokers = parse_inline_list_or_csv(bs);
    }
    if let Some(sp) = props.get("security.protocol") {
        prof.security_protocol = Some(unquote_scalar(sp));
    }
    if let Some(mech) = props.get("sasl.mechanism") {
        prof.sasl_mechanism = Some(unquote_scalar(mech));
    }
    if let Some(user) = props.get("sasl.username") {
        let u = unquote_scalar(user);
        if !u.is_empty() {
            prof.username = Some(u);
        }
    }
    if let Some(pw) = props.get("sasl.password")
        && !unquote_scalar(pw).is_empty()
    {
        prof.had_password = true;
    }
    if let Some(jaas) = props.get("sasl.jaas.config") {
        prof.jaas_config = Some(jaas.clone());
    }
    if let Some(ca) = props
        .get("ssl.ca.location")
        .or_else(|| props.get("ssl.truststore.location"))
    {
        let p = unquote_scalar(ca);
        if !p.is_empty() {
            prof.tls_ca_path = Some(p);
        }
    }
    if let Some(alg) = props.get("ssl.endpoint.identification.algorithm") {
        let a = unquote_scalar(alg);
        prof.tls_verify_hostname = Some(!a.is_empty());
    }
    if let Some(cid) = props.get("client.id") {
        let c = unquote_scalar(cid);
        if !c.is_empty() {
            prof.name = Some(c);
        }
    }

    Ok(prof)
}

/// Parse Redpanda Console YAML (`console.yaml`) and `rpk` YAML profiles (single or multi-profile).
fn parse_redpanda_yaml(raw: &str) -> QbResult<Vec<RawKafkaProfile>> {
    let mut profiles: Vec<RawKafkaProfile> = Vec::new();
    let mut current = RawKafkaProfile::default();
    let mut in_profiles_list = false;
    let mut profiles_indent: usize = 0;
    let mut profile_item_indent: Option<usize> = None;

    // Track YAML nested path stack: (indent, key_lowercase)
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut in_brokers_seq = false;
    let mut brokers_seq_indent: usize = 0;

    for raw_line in raw.lines() {
        let trimmed_start = raw_line.trim_start();
        if trimmed_start.is_empty() || trimmed_start.starts_with('#') || trimmed_start == "---" {
            continue;
        }
        let indent = raw_line.len() - trimmed_start.len();

        // Sequence item under `brokers:` MUST be checked before outer `profiles:` list items.
        if in_brokers_seq {
            if trimmed_start.starts_with('-') && indent >= brokers_seq_indent {
                let item = strip_yaml_inline_comment(trimmed_start[1..].trim());
                let host = unquote_scalar(item);
                if !host.is_empty() {
                    current.brokers.push(host);
                }
                continue;
            }
            if indent <= brokers_seq_indent {
                in_brokers_seq = false;
            }
        }

        // Check for list item inside `profiles:` (multi-profile rpk.yaml)
        if in_profiles_list && indent <= profiles_indent && !trimmed_start.starts_with('-') {
            in_profiles_list = false;
            profile_item_indent = None;
        }
        if in_profiles_list && trimmed_start.starts_with('-') && indent >= profiles_indent {
            let expected_item_indent = *profile_item_indent.get_or_insert(indent);
            if indent == expected_item_indent {
                if !current.brokers.is_empty() || current.name.is_some() {
                    profiles.push(std::mem::take(&mut current));
                }
                in_brokers_seq = false;
                stack.retain(|(ind, _)| *ind < indent);
                let after_dash = trimmed_start[1..].trim_start();
                if let Some((k, v)) = split_yaml_kv(after_dash) {
                    let kl = k.to_ascii_lowercase();
                    let val = strip_yaml_inline_comment(v);
                    if val.is_empty() {
                        stack.push((indent + 2, kl));
                    } else {
                        apply_redpanda_kv(&mut current, &stack, &kl, val);
                    }
                }
                continue;
            }
        }

        // Unwind path stack to current indentation level
        while let Some(&(top_indent, _)) = stack.last() {
            if top_indent >= indent {
                stack.pop();
            } else {
                break;
            }
        }

        let Some((key_raw, val_raw)) = split_yaml_kv(trimmed_start) else {
            continue;
        };
        let key = key_raw.trim().to_ascii_lowercase();
        let val = strip_yaml_inline_comment(val_raw);

        if key == "profiles" && val.is_empty() {
            in_profiles_list = true;
            profiles_indent = indent;
            stack.push((indent, key));
            continue;
        }

        if key == "brokers" || key == "seed_brokers" || key == "bootstrap_servers" {
            if val.is_empty() {
                in_brokers_seq = true;
                brokers_seq_indent = indent;
                stack.push((indent, key));
            } else {
                current.brokers.extend(parse_inline_list_or_csv(val));
            }
            continue;
        }

        if val.is_empty() {
            stack.push((indent, key));
        } else {
            apply_redpanda_kv(&mut current, &stack, &key, val);
        }
    }

    if !current.brokers.is_empty() || current.name.is_some() {
        profiles.push(current);
    }

    Ok(profiles)
}

fn split_yaml_kv(line: &str) -> Option<(&str, &str)> {
    let mut in_single = false;
    let mut in_double = false;
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        let b = bytes[i];
        if b == b'\'' && !in_double {
            in_single = !in_single;
        } else if b == b'"' && !in_single {
            in_double = !in_double;
        } else if b == b':' && !in_single && !in_double {
            let next_ok = i + 1 == bytes.len() || bytes[i + 1].is_ascii_whitespace();
            if next_ok {
                return Some((line[..i].trim(), line[i + 1..].trim()));
            }
        }
    }
    None
}

fn stack_has(stack: &[(usize, String)], name: &str) -> bool {
    stack.iter().any(|(_, k)| k == name)
}

fn apply_redpanda_kv(prof: &mut RawKafkaProfile, stack: &[(usize, String)], key: &str, val: &str) {
    let in_tls = stack_has(stack, "tls");
    let in_sasl = stack_has(stack, "sasl");
    // Ignore non-Kafka sibling sections in rpk.yaml / console.yaml (e.g. admin_api, schema_registry, connect).
    let in_other_api = stack_has(stack, "admin_api")
        || stack_has(stack, "admin")
        || stack_has(stack, "schemaregistry")
        || stack_has(stack, "schema_registry")
        || stack_has(stack, "connect")
        || stack_has(stack, "redpanda_admin");
    if in_other_api {
        return;
    }

    let scalar = unquote_scalar(val);
    match key {
        "name" | "clustername" | "cluster_name" if !in_tls && !in_sasl => {
            if !scalar.is_empty() && prof.name.is_none() {
                prof.name = Some(scalar);
            }
        }
        "enabled" if in_tls => {
            if let Some(b) = parse_bool_scalar(val) {
                prof.tls_enabled = Some(b);
            }
        }
        "insecureskiptlsverify" | "insecure_skip_verify" | "insecureskipverify" if in_tls => {
            if let Some(b) = parse_bool_scalar(val) {
                prof.tls_insecure = b;
            }
        }
        "cafilepath" | "ca_file" | "cafile" | "ca_cert" if in_tls => {
            if !scalar.is_empty() {
                prof.tls_ca_path = Some(scalar);
                if prof.tls_enabled.is_none() {
                    prof.tls_enabled = Some(true);
                }
            }
        }
        "enabled" if in_sasl => {
            if let Some(b) = parse_bool_scalar(val) {
                prof.sasl_enabled = Some(b);
            }
        }
        "username" | "user" if in_sasl => {
            if !scalar.is_empty() {
                prof.username = Some(scalar);
                if prof.sasl_enabled.is_none() {
                    prof.sasl_enabled = Some(true);
                }
            }
        }
        "password" | "pass" if in_sasl => {
            if !scalar.is_empty() {
                prof.had_password = true;
            }
        }
        "mechanism" | "saslmechanism" | "sasl_mechanism" if in_sasl || !in_tls => {
            if !scalar.is_empty() {
                prof.sasl_mechanism = Some(scalar);
                if prof.sasl_enabled.is_none() {
                    prof.sasl_enabled = Some(true);
                }
            }
        }
        "securityprotocol" | "security_protocol" | "protocol"
            if !in_tls && !in_sasl && !scalar.is_empty() =>
        {
            prof.security_protocol = Some(scalar);
        }
        _ => {}
    }
}

/// Parse Lenses.io connection exports in either JSON (`lenses-cli` / REST API) or YAML format.
fn parse_lenses_config(raw: &str) -> QbResult<Vec<RawKafkaProfile>> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        let val: Value = serde_json::from_str(trimmed).map_err(|e| {
            QbError::new(
                ErrorCode::InvalidArgument,
                format!("invalid Lenses.io JSON: {e}"),
            )
        })?;
        let items: Vec<&Value> = match &val {
            Value::Array(arr) => arr.iter().collect(),
            Value::Object(map) => {
                if let Some(Value::Array(arr)) =
                    map.get("values").or_else(|| map.get("connections"))
                {
                    arr.iter().collect()
                } else {
                    vec![&val]
                }
            }
            _ => Vec::new(),
        };
        let mut out = Vec::new();
        for item in items {
            if let Some(prof) = parse_lenses_json_object(item) {
                out.push(prof);
            }
        }
        return Ok(out);
    }

    parse_lenses_yaml(trimmed)
}

fn parse_lenses_json_object(obj: &Value) -> Option<RawKafkaProfile> {
    let map = obj.as_object()?;
    if let Some(tname) = map
        .get("templateName")
        .or_else(|| map.get("type"))
        .and_then(Value::as_str)
    {
        let low = tname.to_ascii_lowercase();
        if !low.is_empty() && !low.contains("kafka") {
            return None;
        }
    }

    let mut kv: BTreeMap<String, Value> = BTreeMap::new();
    // Collect top-level fields
    for (k, v) in map {
        kv.insert(k.to_ascii_lowercase(), v.clone());
    }
    // Flatten `configuration` (either array of `{key, value}` or object of `key -> value` / `{value: ...}`)
    if let Some(cfg) = map.get("configuration").or_else(|| map.get("config")) {
        match cfg {
            Value::Array(entries) => {
                for entry in entries {
                    if let Some(em) = entry.as_object()
                        && let Some(k) = em
                            .get("key")
                            .or_else(|| em.get("name"))
                            .and_then(Value::as_str)
                        && let Some(v) = em.get("value")
                    {
                        kv.insert(k.to_ascii_lowercase(), v.clone());
                    }
                }
            }
            Value::Object(cfg_map) => {
                for (k, v) in cfg_map {
                    let unwrapped = v
                        .as_object()
                        .and_then(|inner| inner.get("value"))
                        .unwrap_or(v);
                    kv.insert(k.to_ascii_lowercase(), unwrapped.clone());
                }
            }
            _ => {}
        }
    }

    let mut prof = RawKafkaProfile {
        name: map
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        ..RawKafkaProfile::default()
    };

    for broker_key in [
        "kafkabootstrapservers",
        "bootstrapservers",
        "bootstrap.servers",
        "brokers",
    ] {
        if let Some(bv) = kv.get(broker_key) {
            match bv {
                Value::String(s) => prof.brokers.extend(parse_inline_list_or_csv(s)),
                Value::Array(arr) => {
                    for el in arr {
                        if let Some(s) = el.as_str() {
                            prof.brokers.extend(parse_inline_list_or_csv(s));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if prof.brokers.is_empty() {
        return None;
    }

    for proto_key in ["protocol", "securityprotocol", "security.protocol"] {
        if let Some(s) = kv.get(proto_key).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            prof.security_protocol = Some(s.trim().to_owned());
        }
    }
    for mech_key in ["saslmechanism", "sasl.mechanism", "mechanism"] {
        if let Some(s) = kv.get(mech_key).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            prof.sasl_mechanism = Some(s.trim().to_owned());
        }
    }
    for jaas_key in ["sasljaasconfig", "sasl.jaas.config"] {
        if let Some(s) = kv.get(jaas_key).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            prof.jaas_config = Some(s.to_owned());
        }
    }
    for user_key in ["saslusername", "sasl.username", "username"] {
        if let Some(s) = kv.get(user_key).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            prof.username = Some(s.trim().to_owned());
        }
    }
    for pw_key in ["saslpassword", "sasl.password", "password"] {
        if let Some(s) = kv.get(pw_key).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            prof.had_password = true;
        }
    }
    for ca_key in [
        "ssltruststorelocation",
        "ssl.truststore.location",
        "ssl.ca.location",
        "cafile",
    ] {
        if let Some(s) = kv.get(ca_key).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            prof.tls_ca_path = Some(s.trim().to_owned());
        }
    }
    if let Some(props_obj) = kv.get("additionalproperties").and_then(Value::as_object) {
        if let Some(s) = props_obj.get("sasl.jaas.config").and_then(Value::as_str)
            && prof.jaas_config.is_none()
        {
            prof.jaas_config = Some(s.to_owned());
        }
        if let Some(s) = props_obj.get("sasl.mechanism").and_then(Value::as_str)
            && prof.sasl_mechanism.is_none()
        {
            prof.sasl_mechanism = Some(s.to_owned());
        }
        if let Some(s) = props_obj.get("security.protocol").and_then(Value::as_str)
            && prof.security_protocol.is_none()
        {
            prof.security_protocol = Some(s.to_owned());
        }
    }

    Some(prof)
}

/// Parse Lenses.io YAML connection exports (`templateName: Kafka`, `configuration:` nested `key: value:` or flat).
fn parse_lenses_yaml(raw: &str) -> QbResult<Vec<RawKafkaProfile>> {
    let mut prof = RawKafkaProfile::default();
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut in_brokers_seq = false;
    let mut brokers_seq_indent: usize = 0;

    for raw_line in raw.lines() {
        let trimmed = raw_line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" {
            continue;
        }
        let indent = raw_line.len() - trimmed.len();

        if in_brokers_seq {
            if trimmed.starts_with('-') && indent >= brokers_seq_indent {
                let item = unquote_scalar(strip_yaml_inline_comment(trimmed[1..].trim()));
                if !item.is_empty() {
                    prof.brokers.push(item);
                }
                continue;
            }
            if indent <= brokers_seq_indent {
                in_brokers_seq = false;
            }
        }

        while let Some(&(top_ind, _)) = stack.last() {
            if top_ind >= indent {
                stack.pop();
            } else {
                break;
            }
        }

        let Some((k_raw, v_raw)) = split_yaml_kv(trimmed) else {
            continue;
        };
        let key = k_raw.trim().to_ascii_lowercase();
        let val = strip_yaml_inline_comment(v_raw);

        // Lenses YAML nests values like `kafkaBootstrapServers:\n  value: "host:9092"`
        let effective_key = if key == "value" {
            stack
                .last()
                .map(|(_, parent)| parent.as_str())
                .unwrap_or("value")
        } else {
            key.as_str()
        };

        if val.is_empty() {
            if matches!(
                effective_key,
                "kafkabootstrapservers" | "bootstrapservers" | "brokers"
            ) {
                in_brokers_seq = true;
                brokers_seq_indent = indent;
            }
            stack.push((indent, key));
            continue;
        }

        let scalar = unquote_scalar(val);
        match effective_key {
            "name" if stack.is_empty() => {
                if !scalar.is_empty() {
                    prof.name = Some(scalar);
                }
            }
            "kafkabootstrapservers" | "bootstrapservers" | "bootstrap.servers" | "brokers" => {
                prof.brokers.extend(parse_inline_list_or_csv(val));
            }
            "protocol" | "securityprotocol" | "security.protocol" => {
                if !scalar.is_empty() {
                    prof.security_protocol = Some(scalar);
                }
            }
            "saslmechanism" | "sasl.mechanism" | "mechanism" => {
                if !scalar.is_empty() {
                    prof.sasl_mechanism = Some(scalar);
                }
            }
            "sasljaasconfig" | "sasl.jaas.config" => {
                if !scalar.is_empty() {
                    prof.jaas_config = Some(scalar);
                }
            }
            "saslusername" | "sasl.username" | "username" => {
                if !scalar.is_empty() {
                    prof.username = Some(scalar);
                }
            }
            "saslpassword" | "sasl.password" | "password" => {
                if !scalar.is_empty() {
                    prof.had_password = true;
                }
            }
            "ssltruststorelocation" | "ssl.truststore.location" | "ssl.ca.location" | "cafile"
                if !scalar.is_empty() =>
            {
                prof.tls_ca_path = Some(scalar);
            }
            _ => {}
        }
    }

    if prof.brokers.is_empty() {
        return Ok(Vec::new());
    }
    Ok(vec![prof])
}

fn strip_broker_scheme(raw: &str) -> &str {
    let t = raw.trim();
    if let Some((_, rest)) = t.split_once("://") {
        rest.trim_end_matches('/')
    } else {
        t
    }
}

fn split_single_broker(broker: &str) -> (String, u16) {
    let clean = strip_broker_scheme(broker);
    if let Some(bracketed) = clean.strip_prefix('[')
        && let Some((ip, rest)) = bracketed.split_once(']')
    {
        let port = rest
            .strip_prefix(':')
            .and_then(|p| p.parse::<u16>().ok())
            .unwrap_or(9092);
        return (ip.to_owned(), port);
    }
    if let Some((h, p_str)) = clean.rsplit_once(':')
        && !h.contains(':')
        && let Ok(p) = p_str.parse::<u16>()
    {
        return (h.to_owned(), p);
    }
    (clean.to_owned(), 9092)
}

fn finalize_profile(
    mut raw: RawKafkaProfile,
    source_format: &str,
    default_name: Option<&str>,
) -> QbResult<Option<ImportedKafkaConnection>> {
    // Deduplicate and clean brokers
    let mut cleaned_brokers: Vec<String> = Vec::new();
    for b in raw.brokers {
        let c = strip_broker_scheme(&b).trim().to_owned();
        if !c.is_empty() && !cleaned_brokers.contains(&c) {
            cleaned_brokers.push(c);
        }
    }
    if cleaned_brokers.is_empty() {
        return Ok(None);
    }

    if let Some(ref jaas) = raw.jaas_config {
        let (jaas_user, jaas_pw, inferred_mech) = parse_jaas_credentials(jaas);
        if raw.username.is_none() {
            raw.username = jaas_user;
        }
        if jaas_pw {
            raw.had_password = true;
        }
        if raw.sasl_mechanism.is_none()
            && let Some(m) = inferred_mech
        {
            raw.sasl_mechanism = Some(m.to_owned());
        }
    }

    let (first_host, first_port) = split_single_broker(&cleaned_brokers[0]);
    if first_host.trim().is_empty() {
        return Ok(None);
    }
    // Preserve full multi-broker bootstrap list in `host` when >1 broker is configured.
    let host_field = if cleaned_brokers.len() > 1 {
        cleaned_brokers.join(",")
    } else {
        first_host.clone()
    };

    let proto_upper = raw
        .security_protocol
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();

    let tls_from_proto = match proto_upper.as_str() {
        "SSL" | "SASL_SSL" => Some(true),
        "PLAINTEXT" | "SASL_PLAINTEXT" => Some(false),
        _ => None,
    };
    let tls_enabled = raw.tls_enabled.or(tls_from_proto).unwrap_or(false);
    let tls_mode = if !tls_enabled {
        TlsMode::Disable
    } else if raw.tls_insecure {
        TlsMode::Require
    } else if raw.tls_verify_hostname == Some(false) {
        TlsMode::VerifyCa
    } else {
        TlsMode::VerifyFull
    };

    let sasl_from_proto = matches!(proto_upper.as_str(), "SASL_PLAINTEXT" | "SASL_SSL");
    let sasl_active = raw.sasl_enabled.unwrap_or(
        sasl_from_proto
            || raw.sasl_mechanism.is_some()
            || raw.username.is_some()
            || raw.had_password,
    );
    let sasl_mechanism = if !sasl_active {
        "none".to_owned()
    } else {
        let norm = normalize_sasl_mechanism(raw.sasl_mechanism.as_deref());
        if norm == "none" {
            "PLAIN".to_owned()
        } else {
            norm
        }
    };

    let is_local = first_host.eq_ignore_ascii_case("localhost")
        || first_host == "127.0.0.1"
        || first_host == "::1";
    let env = if is_local {
        EnvironmentKind::Local
    } else if raw
        .name
        .as_deref()
        .is_some_and(|n| n.to_ascii_lowercase().contains("prod"))
        || first_host.to_ascii_lowercase().contains("prod")
    {
        EnvironmentKind::Production
    } else {
        EnvironmentKind::Staging
    };

    let prefix_label = match source_format {
        "redpanda" => "Redpanda",
        "lenses" => "Lenses Kafka",
        _ => "Apache Kafka",
    };
    let conn_name = raw
        .name
        .or_else(|| {
            default_name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| format!("{prefix_label} ({first_host})"));

    let config = ConnectionConfig {
        id: Uuid::now_v7().to_string(),
        name: conn_name,
        engine: EngineKind::Kafka,
        environment: env,
        host: host_field,
        port: first_port,
        database: Some("kafka".to_owned()),
        username: raw.username,
        file_path: None,
        tls_mode,
        tls_ca_path: raw.tls_ca_path,
        ssh: None,
        safe_mode: match env {
            EnvironmentKind::Production => SafeModeLevel::Guarded,
            EnvironmentKind::Staging => SafeModeLevel::Alert,
            EnvironmentKind::Local => SafeModeLevel::Off,
        },
        ai_policy: AiPrivacyPolicy::Ask,
        folder: None,
        tags: vec![source_format.to_owned()],
        favorite: false,
        secret_envelope_id: None,
        read_only: false,
    };

    Ok(Some(ImportedKafkaConnection {
        config,
        sasl_mechanism,
        source_format: source_format.to_owned(),
        had_password: raw.had_password,
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn imports_redpanda_console_and_rpk_multi_profile_yaml() {
        let console_yaml = r#"
kafka:
  brokers:
    - seed-abc.cloud.redpanda.com:9092
    - seed-def.cloud.redpanda.com:9092
  tls:
    enabled: true
    caFilepath: /etc/ssl/redpanda-ca.pem
  sasl:
    enabled: true
    username: rp-admin
    password: never-serialized-secret
    mechanism: SCRAM-SHA-256
schemaRegistry:
  enabled: true
  urls:
    - https://sr.example.com
"#;
        let imported = import_kafka_config(console_yaml, "auto", Some("Redpanda Cloud")).unwrap();
        assert_eq!(imported.len(), 1);
        let item = &imported[0];
        assert_eq!(item.source_format, "redpanda");
        assert_eq!(item.config.name, "Redpanda Cloud");
        assert_eq!(
            item.config.host,
            "seed-abc.cloud.redpanda.com:9092,seed-def.cloud.redpanda.com:9092"
        );
        assert_eq!(item.config.port, 9092);
        assert_eq!(item.config.tls_mode, TlsMode::VerifyFull);
        assert_eq!(
            item.config.tls_ca_path.as_deref(),
            Some("/etc/ssl/redpanda-ca.pem")
        );
        assert_eq!(item.sasl_mechanism, "SCRAM-SHA-256");
        assert_eq!(item.config.username.as_deref(), Some("rp-admin"));
        assert!(item.had_password);

        let rpk_profiles = r#"
version: 8
profiles:
  - name: local-dev
    kafka_api:
      brokers:
        - 127.0.0.1:19092
      tls:
        enabled: false
  - name: prod-stream
    kafka_api:
      brokers:
        - b1.prod.internal:9093
      tls:
        enabled: true
        insecure_skip_verify: true
      sasl:
        user: ops
        password: secret
        mechanism: SCRAM-SHA-512
"#;
        let multi = import_kafka_config(rpk_profiles, "redpanda", None).unwrap();
        assert_eq!(multi.len(), 2);
        assert_eq!(multi[0].config.name, "local-dev");
        assert_eq!(multi[0].config.port, 19092);
        assert_eq!(multi[0].config.tls_mode, TlsMode::Disable);
        assert_eq!(multi[0].sasl_mechanism, "none");
        assert_eq!(multi[1].config.name, "prod-stream");
        assert_eq!(multi[1].config.environment, EnvironmentKind::Production);
        assert_eq!(multi[1].config.tls_mode, TlsMode::Require);
        assert_eq!(multi[1].sasl_mechanism, "SCRAM-SHA-512");
        assert_eq!(multi[1].config.username.as_deref(), Some("ops"));
        assert!(multi[1].had_password);
    }

    #[test]
    fn imports_lenses_io_json_and_yaml() {
        let lenses_json = r#"
        [
          {
            "name": "lenses-prod-kafka",
            "templateName": "Kafka",
            "configuration": [
              {"key": "kafkaBootstrapServers", "value": "pkc-123.us-east-1.aws.confluent.cloud:9092"},
              {"key": "protocol", "value": "SASL_SSL"},
              {"key": "saslMechanism", "value": "PLAIN"},
              {"key": "saslJaasConfig", "value": "org.apache.kafka.common.security.plain.PlainLoginModule required username=\"APIKEY123\" password=\"TOPSECRET\";"}
            ]
          },
          {
            "name": "schema-registry",
            "templateName": "SchemaRegistry",
            "configuration": [{"key": "urls", "value": "https://sr.example.com"}]
          }
        ]
        "#;
        let res = import_kafka_config(lenses_json, "auto", None).unwrap();
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].source_format, "lenses");
        assert_eq!(res[0].config.name, "lenses-prod-kafka");
        assert_eq!(res[0].config.environment, EnvironmentKind::Production);
        assert_eq!(res[0].config.tls_mode, TlsMode::VerifyFull);
        assert_eq!(res[0].sasl_mechanism, "PLAIN");
        assert_eq!(res[0].config.username.as_deref(), Some("APIKEY123"));
        assert!(res[0].had_password);

        let lenses_yaml = r#"
name: staging-kafka
templateName: Kafka
configuration:
  kafkaBootstrapServers:
    value: "kafka.staging.internal:9094"
  protocol:
    value: "SASL_SSL"
  saslMechanism:
    value: "SCRAM-SHA-256"
  saslJaasConfig:
    value: 'org.apache.kafka.common.security.scram.ScramLoginModule required username="svc-lenses" password="pw";'
  sslTruststoreLocation:
    value: "/etc/lenses/ca.pem"
"#;
        let yres = import_kafka_config(lenses_yaml, "auto", None).unwrap();
        assert_eq!(yres.len(), 1);
        assert_eq!(yres[0].source_format, "lenses");
        assert_eq!(yres[0].config.host, "kafka.staging.internal");
        assert_eq!(yres[0].config.port, 9094);
        assert_eq!(yres[0].sasl_mechanism, "SCRAM-SHA-256");
        assert_eq!(yres[0].config.username.as_deref(), Some("svc-lenses"));
        assert_eq!(
            yres[0].config.tls_ca_path.as_deref(),
            Some("/etc/lenses/ca.pem")
        );
    }

    #[test]
    fn imports_standard_kafka_client_properties() {
        let props = r#"
# Confluent Cloud client.properties
bootstrap.servers=pkc-999.ap-southeast-1.aws.confluent.cloud:9092
security.protocol=SASL_SSL
sasl.mechanism=PLAIN
sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required username="MYKEY" password="MYPASSWORD";
ssl.endpoint.identification.algorithm=
"#;
        let res = import_kafka_config(props, "auto", Some("Confluent SG")).unwrap();
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].source_format, "properties");
        assert_eq!(res[0].config.name, "Confluent SG");
        assert_eq!(
            res[0].config.host,
            "pkc-999.ap-southeast-1.aws.confluent.cloud"
        );
        assert_eq!(res[0].config.port, 9092);
        assert_eq!(res[0].config.tls_mode, TlsMode::VerifyCa);
        assert_eq!(res[0].sasl_mechanism, "PLAIN");
        assert_eq!(res[0].config.username.as_deref(), Some("MYKEY"));
        assert!(res[0].had_password);
    }
}
