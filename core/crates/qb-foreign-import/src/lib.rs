//! Clean-room 1-click importers for TablePlus `Connections.plist`, connection URLs,
//! and DBeaver JSON definitions (`PRD.md` §5.1).
//!
//! Passwords and SSH private keys are NEVER imported into plaintext JSON; imported
//! connections carry `secret_envelope_id = None` so users store credentials safely in
//! the native OS vault or Suite `qb1` E2EE sync.

use qb_core::{
    AiPrivacyPolicy, ConnectionConfig, EngineKind, EnvironmentKind, ErrorCode, QbError, QbResult,
    SafeModeLevel, SshAuthKind, SshConfig, TlsMode,
};
use uuid::Uuid;

pub mod kafka_import;
pub use kafka_import::{ImportedKafkaConnection, import_kafka_config};

/// Parse a connection URI (`postgres://`, `mysql://`, `sqlite://`, `redis://`, `mongodb://`, `clickhouse://`, `mssql://`).
pub fn import_connection_url(raw: &str, name: Option<&str>) -> QbResult<ConnectionConfig> {
    let trimmed = raw.trim();
    let (scheme, rest) = trimmed.split_once("://").ok_or_else(|| {
        QbError::new(
            ErrorCode::InvalidArgument,
            "connection URL must contain scheme://",
        )
    })?;

    let engine = match scheme.to_ascii_lowercase().as_str() {
        "postgres" | "postgresql" => EngineKind::Postgres,
        "mysql" | "mariadb" => EngineKind::Mysql,
        "sqlite" | "sqlite3" | "file" => EngineKind::Sqlite,
        "duckdb" => EngineKind::Duckdb,
        "redis" | "rediss" | "valkey" => EngineKind::Redis,
        "kafka" | "kafkas" | "redpanda" => EngineKind::Kafka,
        "mongodb" | "mongodb+srv" => EngineKind::Mongodb,
        "clickhouse" | "clickhouses" => EngineKind::Clickhouse,
        "mssql" | "sqlserver" => EngineKind::Mssql,
        "cassandra" | "cql" => EngineKind::Cassandra,
        other => {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                format!("unsupported URL scheme {other}"),
            ));
        }
    };

    let (rest, frag) = rest.split_once('#').unwrap_or((rest, ""));

    if matches!(engine, EngineKind::Sqlite | EngineKind::Duckdb) {
        let path = percent_decode(rest.split('?').next().unwrap_or(rest));
        if path.trim().is_empty() {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                "SQLite/DuckDB URL is missing a file path",
            ));
        }
        return Ok(ConnectionConfig {
            id: Uuid::now_v7().to_string(),
            name: name.unwrap_or("Local File DB").to_owned(),
            engine,
            environment: EnvironmentKind::Local,
            host: String::new(),
            port: 0,
            database: None,
            username: None,
            file_path: Some(path),
            tls_mode: TlsMode::Disable,
            tls_ca_path: None,
            ssh: None,
            safe_mode: SafeModeLevel::Off,
            ai_policy: AiPrivacyPolicy::Ask,
            folder: Some("LOCAL".to_owned()),
            tags: Vec::new(),
            favorite: false,
            secret_envelope_id: None,
            read_only: false,
        });
    }

    let (before_query, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (authority, db_part) = before_query.split_once('/').unwrap_or((before_query, ""));
    // Guard against unencoded `/`, `?`, or `#` in a password leaking secret text into `database`,
    // `query`, or `fragment` (e.g. `postgres://alice:my#pw@host/db`).
    if db_part.contains('@') || query.contains('@') || frag.contains('@') {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "malformed connection URL: percent-encode reserved characters ('/', '?', '#', '@') in credentials",
        ));
    }
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((u, h)) => (Some(u), h),
        None => (None, authority),
    };
    let username = userinfo
        .map(|u| percent_decode(u.split(':').next().unwrap_or(u)))
        .filter(|s| !s.is_empty());
    let (host, port) = parse_host_port(hostport, engine.default_port())?;
    if host.trim().is_empty() {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "connection URL is missing host",
        ));
    }

    let scheme_low = scheme.to_ascii_lowercase();
    let tls_param = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| {
            k.eq_ignore_ascii_case("sslmode")
                || k.eq_ignore_ascii_case("ssl-mode")
                || k.eq_ignore_ascii_case("tls")
                || k.eq_ignore_ascii_case("encrypt")
        })
        .map(|(_, v)| percent_decode(v).trim().to_ascii_lowercase());
    let tls_mode = match tls_param.as_deref() {
        Some("verify-full" | "verify_full" | "verify_identity" | "strict") => TlsMode::VerifyFull,
        Some("verify-ca" | "verify_ca") => TlsMode::VerifyCa,
        Some(
            "require" | "required" | "mandatory" | "skip-verify" | "skip_verify" | "true" | "1",
        ) => TlsMode::Require,
        Some("disable" | "disabled" | "false" | "0" | "none") => TlsMode::Disable,
        Some("prefer" | "preferred" | "allow") => TlsMode::Prefer,
        None | Some("") => {
            if matches!(
                scheme_low.as_str(),
                "rediss" | "kafkas" | "clickhouses" | "mongodb+srv"
            ) {
                TlsMode::VerifyFull
            } else {
                TlsMode::Prefer
            }
        }
        Some(other) => {
            return Err(QbError::new(
                ErrorCode::InvalidArgument,
                format!("unsupported TLS mode '{other}' in connection URL"),
            ));
        }
    };

    let tls_ca_path = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| k.eq_ignore_ascii_case("sslrootcert"))
        .map(|(_, v)| percent_decode(v).trim().to_owned())
        .filter(|s| !s.is_empty());

    let environment =
        if host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1" {
            EnvironmentKind::Local
        } else {
            EnvironmentKind::Staging
        };

    let database = if db_part.is_empty() {
        None
    } else {
        Some(percent_decode(db_part))
    };

    let display_name = name
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{} ({host})", engine.badge_code()));

    Ok(ConnectionConfig {
        id: Uuid::now_v7().to_string(),
        name: display_name,
        engine,
        environment,
        host,
        port,
        database,
        username,
        file_path: None,
        tls_mode,
        tls_ca_path,
        ssh: None,
        safe_mode: match environment {
            EnvironmentKind::Production => SafeModeLevel::Guarded,
            EnvironmentKind::Staging => SafeModeLevel::Alert,
            EnvironmentKind::Local => SafeModeLevel::Off,
        },
        ai_policy: AiPrivacyPolicy::Ask,
        folder: None,
        tags: Vec::new(),
        favorite: false,
        secret_envelope_id: None,
        read_only: false,
    })
}

/// Parse an XML Apple property list (`Connections.plist` exported/stored by TablePlus)
/// using a clean-room recursive plist value parser that handles both root `<array>` and
/// root `<dict>` wrapping `<array>` without leaking nested `<array>`/`<dict>` keys.
pub fn import_tableplus_plist_xml(xml: &str) -> QbResult<Vec<ConnectionConfig>> {
    let mut dicts = Vec::new();
    let mut cursor = xml;
    while let Some((val, rest)) = parse_next_plist_value(cursor) {
        collect_connection_dicts(&val, &mut dicts);
        cursor = rest;
    }

    let mut results = Vec::new();
    for pairs in dicts {
        let Some(driver) = pairs.get("Driver") else {
            continue;
        };

        let engine = match driver.trim().to_ascii_lowercase().as_str() {
            "postgresql" | "postgres" | "cockroach" => EngineKind::Postgres,
            "mysql" | "mariadb" => EngineKind::Mysql,
            "sqlite" => EngineKind::Sqlite,
            "duckdb" => EngineKind::Duckdb,
            "microsoftsqlserver" | "mssql" => EngineKind::Mssql,
            "clickhouse" => EngineKind::Clickhouse,
            "redis" => EngineKind::Redis,
            "mongodb" => EngineKind::Mongodb,
            "cassandra" => EngineKind::Cassandra,
            _ => continue,
        };

        let env_raw = pairs
            .get("Enviroment")
            .or_else(|| pairs.get("Environment"))
            .map(String::as_str)
            .unwrap_or("local");
        let environment = match env_raw.trim().to_ascii_lowercase().as_str() {
            "production" | "prod" => EnvironmentKind::Production,
            "staging" | "stage" | "stg" => EnvironmentKind::Staging,
            _ => EnvironmentKind::Local,
        };

        let host = pairs.get("DatabaseHost").cloned().unwrap_or_default();
        let port = pairs
            .get("DatabasePort")
            .and_then(|p| p.trim().parse::<u16>().ok())
            .unwrap_or_else(|| engine.default_port());
        let database = pairs.get("DatabaseName").filter(|s| !s.is_empty()).cloned();
        let file_path = if matches!(engine, EngineKind::Sqlite | EngineKind::Duckdb) {
            pairs
                .get("DatabasePath")
                .filter(|s| !s.is_empty())
                .or_else(|| pairs.get("DatabaseName").filter(|s| !s.is_empty()))
                .cloned()
        } else {
            None
        };

        let over_ssh_enabled = pairs
            .get("OverSSH")
            .is_none_or(|v| !v.trim().eq_ignore_ascii_case("false") && v.trim() != "0");
        let ssh = if over_ssh_enabled {
            pairs
                .get("ServerAddress")
                .filter(|h| !h.is_empty())
                .map(|ssh_host| {
                    let pk_path = pairs
                        .get("ServerPrivateKeyName")
                        .filter(|s| !s.is_empty())
                        .cloned();
                    SshConfig {
                        enabled: true,
                        host: ssh_host.clone(),
                        port: pairs
                            .get("ServerPort")
                            .and_then(|p| p.trim().parse::<u16>().ok())
                            .unwrap_or(22),
                        username: pairs.get("ServerUser").cloned().unwrap_or_default(),
                        auth_kind: if pk_path.is_some() {
                            SshAuthKind::PrivateKey
                        } else {
                            SshAuthKind::Agent
                        },
                        private_key_path: pk_path,
                        jump_host: None,
                    }
                })
        } else {
            None
        };

        let tls_mode = match pairs
            .get("TlsMode")
            .filter(|s| !s.trim().is_empty())
            .or_else(|| pairs.get("TlsKeyName").filter(|s| !s.trim().is_empty()))
            .map(|v| v.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("verify-full" | "verify_full" | "verify_identity") => TlsMode::VerifyFull,
            Some("verify-ca" | "verify_ca") => TlsMode::VerifyCa,
            Some("require" | "required" | "true" | "1") => TlsMode::Require,
            Some("disable" | "disabled" | "none" | "false" | "0") => TlsMode::Disable,
            Some("prefer" | "preferred" | "allow") | Some("") | None => TlsMode::Prefer,
            Some(_) => TlsMode::Require,
        };

        let name = pairs
            .get("ConnectionName")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("Imported {}", engine.badge_code()));

        results.push(ConnectionConfig {
            id: Uuid::now_v7().to_string(),
            name,
            engine,
            environment,
            host,
            port,
            database,
            username: pairs.get("DatabaseUser").filter(|s| !s.is_empty()).cloned(),
            file_path,
            tls_mode,
            tls_ca_path: None,
            ssh,
            safe_mode: match environment {
                EnvironmentKind::Production => SafeModeLevel::Guarded,
                EnvironmentKind::Staging => SafeModeLevel::Alert,
                EnvironmentKind::Local => SafeModeLevel::Off,
            },
            ai_policy: AiPrivacyPolicy::Ask,
            folder: pairs.get("GroupID").filter(|s| !s.is_empty()).cloned(),
            tags: vec!["imported-tableplus".to_owned()],
            favorite: false,
            secret_envelope_id: None,
            read_only: false,
        });
    }

    Ok(results)
}

#[derive(Debug)]
enum PlistValue {
    Scalar(String),
    Array(Vec<PlistValue>),
    Dict(std::collections::BTreeMap<String, PlistValue>),
}

fn collect_connection_dicts(
    val: &PlistValue,
    out: &mut Vec<std::collections::BTreeMap<String, String>>,
) {
    match val {
        PlistValue::Array(items) => {
            for item in items {
                collect_connection_dicts(item, out);
            }
        }
        PlistValue::Dict(map) => {
            if map.contains_key("Driver") {
                let mut flat = std::collections::BTreeMap::new();
                for (k, v) in map {
                    if let PlistValue::Scalar(s) = v {
                        flat.insert(k.clone(), s.clone());
                    }
                }
                out.push(flat);
            } else {
                for v in map.values() {
                    collect_connection_dicts(v, out);
                }
            }
        }
        PlistValue::Scalar(_) => {}
    }
}

fn parse_next_plist_value(input: &str) -> Option<(PlistValue, &str)> {
    parse_plist_value_depth(input, 0)
}

enum XmlSpecial<'a> {
    NotSpecial,
    Skipped(&'a str),
    Unterminated,
}

fn skip_xml_special(input: &str) -> XmlSpecial<'_> {
    if let Some(after) = input.strip_prefix("<!--") {
        return match after.find("-->") {
            Some(end) => XmlSpecial::Skipped(&after[end + 3..]),
            None => XmlSpecial::Unterminated,
        };
    }
    if let Some(after) = input.strip_prefix("<![CDATA[") {
        return match after.find("]]>") {
            Some(end) => XmlSpecial::Skipped(&after[end + 3..]),
            None => XmlSpecial::Unterminated,
        };
    }
    if let Some(after) = input.strip_prefix("<?") {
        return match after.find("?>") {
            Some(end) => XmlSpecial::Skipped(&after[end + 2..]),
            None => XmlSpecial::Unterminated,
        };
    }
    if input.starts_with("<!") {
        // Handle `<!DOCTYPE ... [ ... ]>` internal subsets safely.
        let bytes = input.as_bytes();
        let mut i = 2usize;
        let mut bracket_depth = 0usize;
        let mut quote: Option<u8> = None;
        while i < bytes.len() {
            let b = bytes[i];
            if let Some(q) = quote {
                if b == q {
                    quote = None;
                }
            } else {
                match b {
                    b'"' | b'\'' => quote = Some(b),
                    b'[' => bracket_depth += 1,
                    b']' => bracket_depth = bracket_depth.saturating_sub(1),
                    b'>' if bracket_depth == 0 => return XmlSpecial::Skipped(&input[i + 1..]),
                    _ => {}
                }
            }
            i += 1;
        }
        return XmlSpecial::Unterminated;
    }
    XmlSpecial::NotSpecial
}

/// Parse an XML start or self-closing tag at `input` (which starts with `<`), returning
/// `(tag_name, is_self_closing, remaining_input)`.
fn parse_xml_start_tag(input: &str) -> Option<(&str, bool, &str)> {
    let body = input.strip_prefix('<')?;
    let bytes = body.as_bytes();
    let mut i = 0usize;
    let mut quote: Option<u8> = None;
    let mut gt_idx = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            gt_idx = Some(i);
            break;
        }
        i += 1;
    }
    let gt = gt_idx?;
    let inside = body[..gt].trim();
    let (head, self_closing) = match inside.strip_suffix('/') {
        Some(h) => (h.trim(), true),
        None => (inside, false),
    };
    let name_end = head
        .find(|c: char| c.is_ascii_whitespace())
        .unwrap_or(head.len());
    let name = &head[..name_end];
    if name.is_empty() {
        return None;
    }
    Some((name, self_closing, &body[gt + 1..]))
}

fn strip_xml_close_tag<'a>(input: &'a str, tag: &str) -> Option<&'a str> {
    let rest = input.strip_prefix("</")?;
    let gt = rest.find('>')?;
    if rest[..gt].trim() == tag {
        Some(&rest[gt + 1..])
    } else {
        None
    }
}

fn find_xml_close_tag(input: &str, tag: &str) -> Option<(usize, usize)> {
    let mut offset = 0usize;
    while let Some(pos) = input[offset..].find("</") {
        let abs = offset + pos;
        let after = &input[abs + 2..];
        let trimmed_start = after.trim_start_matches(|c: char| c.is_ascii_whitespace());
        let ws_leading = after.len() - trimmed_start.len();
        if let Some(after_tag) = trimmed_start.strip_prefix(tag) {
            let after_ws = after_tag.trim_start_matches(|c: char| c.is_ascii_whitespace());
            let ws_trailing = after_tag.len() - after_ws.len();
            if after_ws.starts_with('>') {
                let close_end = abs + 2 + ws_leading + tag.len() + ws_trailing + 1;
                return Some((abs, close_end));
            }
            offset = abs + 2 + ws_leading + tag.len() + ws_trailing;
        } else {
            offset = abs + 2 + ws_leading;
        }
    }
    None
}

fn parse_plist_value_depth(mut input: &str, depth: usize) -> Option<(PlistValue, &str)> {
    if depth > 64 {
        return None;
    }
    loop {
        let lt = input.find('<')?;
        input = &input[lt..];
        match skip_xml_special(input) {
            XmlSpecial::Skipped(after) => {
                input = after;
                continue;
            }
            XmlSpecial::Unterminated => return None,
            XmlSpecial::NotSpecial => {}
        }
        if let Some(after) = strip_xml_close_tag(input, "plist") {
            input = after;
            continue;
        }
        if input.starts_with("</") {
            return None;
        }
        let (tag, self_closing, after_open) = parse_xml_start_tag(input)?;
        match tag {
            "plist" => {
                input = after_open;
                continue;
            }
            "dict" => {
                if self_closing {
                    return Some((
                        PlistValue::Dict(std::collections::BTreeMap::new()),
                        after_open,
                    ));
                }
                let mut map = std::collections::BTreeMap::new();
                let mut rest = after_open;
                loop {
                    let lt2 = rest.find('<')?;
                    rest = &rest[lt2..];
                    match skip_xml_special(rest) {
                        XmlSpecial::Skipped(after_special) => {
                            rest = after_special;
                            continue;
                        }
                        XmlSpecial::Unterminated => return None,
                        XmlSpecial::NotSpecial => {}
                    }
                    if let Some(after_close) = strip_xml_close_tag(rest, "dict") {
                        return Some((PlistValue::Dict(map), after_close));
                    }
                    if let Some(("key", key_self_closing, after_k)) = parse_xml_start_tag(rest) {
                        let (key, next_after_key) = if key_self_closing {
                            (String::new(), after_k)
                        } else {
                            let (k_end, k_after) = find_xml_close_tag(after_k, "key")?;
                            (unescape_xml(&after_k[..k_end]), &after_k[k_after..])
                        };
                        let (val, next_rest) = parse_plist_value_depth(next_after_key, depth + 1)?;
                        map.insert(key, val);
                        rest = next_rest;
                    } else if rest.starts_with("</") {
                        return None;
                    } else {
                        let (_, _, after_unknown) = parse_xml_start_tag(rest)?;
                        rest = after_unknown;
                    }
                }
            }
            "array" => {
                if self_closing {
                    return Some((PlistValue::Array(Vec::new()), after_open));
                }
                let mut items = Vec::new();
                let mut rest = after_open;
                loop {
                    let lt2 = rest.find('<')?;
                    rest = &rest[lt2..];
                    match skip_xml_special(rest) {
                        XmlSpecial::Skipped(after_special) => {
                            rest = after_special;
                            continue;
                        }
                        XmlSpecial::Unterminated => return None,
                        XmlSpecial::NotSpecial => {}
                    }
                    if let Some(after_close) = strip_xml_close_tag(rest, "array") {
                        return Some((PlistValue::Array(items), after_close));
                    }
                    let (item, next_rest) = parse_plist_value_depth(rest, depth + 1)?;
                    items.push(item);
                    rest = next_rest;
                }
            }
            "string" => {
                if self_closing {
                    return Some((PlistValue::Scalar(String::new()), after_open));
                }
                let (end, after_close) = find_xml_close_tag(after_open, "string")?;
                return Some((
                    PlistValue::Scalar(unescape_xml(&after_open[..end])),
                    &after_open[after_close..],
                ));
            }
            "integer" | "real" | "date" | "data" => {
                if self_closing {
                    return Some((PlistValue::Scalar(String::new()), after_open));
                }
                let (end, after_close) = find_xml_close_tag(after_open, tag)?;
                return Some((
                    PlistValue::Scalar(after_open[..end].trim().to_owned()),
                    &after_open[after_close..],
                ));
            }
            "true" | "false" => {
                let rest = if self_closing {
                    after_open
                } else {
                    let (_, after_close) = find_xml_close_tag(after_open, tag)?;
                    &after_open[after_close..]
                };
                return Some((PlistValue::Scalar(tag.to_owned()), rest));
            }
            _ => {
                input = after_open;
            }
        }
    }
}

fn parse_host_port(hostport: &str, default_port: u16) -> QbResult<(String, u16)> {
    if let Some(after_bracket) = hostport.strip_prefix('[') {
        let (ipv6, rest) = after_bracket.split_once(']').ok_or_else(|| {
            QbError::new(
                ErrorCode::InvalidArgument,
                "unclosed IPv6 bracket in connection URL",
            )
        })?;
        if rest.is_empty() {
            return Ok((ipv6.to_owned(), default_port));
        }
        let port_str = rest.strip_prefix(':').ok_or_else(|| {
            QbError::new(
                ErrorCode::InvalidArgument,
                "invalid characters after IPv6 host in connection URL",
            )
        })?;
        let port = port_str.parse::<u16>().map_err(|_| {
            QbError::new(ErrorCode::InvalidArgument, "invalid port in connection URL")
        })?;
        return Ok((ipv6.to_owned(), port));
    }
    let colon_count = hostport.bytes().filter(|&b| b == b':').count();
    if colon_count > 1 {
        return Err(QbError::new(
            ErrorCode::InvalidArgument,
            "IPv6 hosts in connection URLs must be enclosed in [brackets]",
        ));
    }
    match hostport.rsplit_once(':') {
        Some((h, p)) => {
            let port = p.parse::<u16>().map_err(|_| {
                QbError::new(ErrorCode::InvalidArgument, "invalid port in connection URL")
            })?;
            Ok((h.to_owned(), port))
        }
        None => Ok((hostport.to_owned(), default_port)),
    }
}

fn unescape_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after_amp = &rest[amp + 1..];
        // Bound semicolon search to 16 bytes (covers all named & Unicode numeric entities in O(1)).
        if let Some(semi) = after_amp
            .as_bytes()
            .iter()
            .take(16)
            .position(|&b| b == b';')
        {
            let entity = &after_amp[..semi];
            let decoded = match entity {
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "amp" => Some('&'),
                num if num.starts_with("#x") || num.starts_with("#X") => {
                    let digits = &num[2..];
                    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_hexdigit()) {
                        u32::from_str_radix(digits, 16)
                            .ok()
                            .and_then(char::from_u32)
                    } else {
                        None
                    }
                }
                num if num.starts_with('#') => {
                    let digits = &num[1..];
                    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                        digits.parse::<u32>().ok().and_then(char::from_u32)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after_amp[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after_amp;
    }
    out.push_str(rest);
    out
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && bytes[i + 1].is_ascii_hexdigit()
            && bytes[i + 2].is_ascii_hexdigit()
            && let Ok(hex) = core::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imports_tableplus_plist_and_database_urls() {
        let plist = r#"
        <?xml version="1.0" encoding="UTF-8"?>
        <plist version="1.0">
        <array>
          <dict>
            <key>ConnectionName</key><string>PixelHaven Prod</string>
            <key>Driver</key><string>PostgreSQL</string>
            <key>Enviroment</key><string>production</string>
            <key>DatabaseHost</key><string>10.0.4.12</string>
            <key>DatabasePort</key><string>5432</string>
            <key>DatabaseName</key><string>billing</string>
            <key>DatabaseUser</key><string>postgres</string>
            <key>ServerAddress</key><string>bastion-prod.internal</string>
            <key>ServerPort</key><integer>22</integer>
            <key>ServerUser</key><string>ops</string>
          </dict>
        </array>
        </plist>
        "#;

        let conns = import_tableplus_plist_xml(plist).unwrap();
        assert_eq!(conns.len(), 1);
        assert_eq!(conns[0].name, "PixelHaven Prod");
        assert_eq!(conns[0].engine, EngineKind::Postgres);
        assert_eq!(conns[0].environment, EnvironmentKind::Production);
        assert_eq!(conns[0].safe_mode, SafeModeLevel::Guarded);
        assert_eq!(conns[0].ssh.as_ref().unwrap().host, "bastion-prod.internal");

        let url_conn = import_connection_url(
            "postgres://alice:ignored_secret@db.internal:5432/analytics?sslmode=verify-full",
            Some("Analytics"),
        )
        .unwrap();
        assert_eq!(url_conn.host, "db.internal");
        assert_eq!(url_conn.database.as_deref(), Some("analytics"));
        assert_eq!(url_conn.tls_mode, TlsMode::VerifyFull);

        // Plain postgres:// on IPv6 loopback must NOT trigger VerifyFull from trailing 's' in "postgres"!
        let local_pg = import_connection_url("postgres://postgres@[::1]:5433/devdb", None).unwrap();
        assert_eq!(local_pg.host, "::1");
        assert_eq!(local_pg.port, 5433);
        assert_eq!(local_pg.environment, EnvironmentKind::Local);
        assert_eq!(local_pg.tls_mode, TlsMode::Prefer);

        // Percent-encoded username/database and XML double-escaped entities must decode cleanly.
        let enc_pg = import_connection_url(
            "postgres://alice%40acme.com:p%3Ass@db.acme.internal/my%20db?sslmode=verify-ca",
            None,
        )
        .unwrap();
        assert_eq!(enc_pg.username.as_deref(), Some("alice@acme.com"));
        assert_eq!(enc_pg.database.as_deref(), Some("my db"));
        assert_eq!(enc_pg.tls_mode, TlsMode::VerifyCa);
        assert_eq!(unescape_xml("A &amp;lt; B &amp; C"), "A &lt; B & C");

        // Fragment stripping, missing-host rejection, and plist nested dict / OverSSH=false handling
        let frag_pg =
            import_connection_url("postgres://alice@db.internal:5432/appdb#section", None).unwrap();
        assert_eq!(frag_pg.database.as_deref(), Some("appdb"));
        assert!(import_connection_url("postgres://:5432/appdb", None).is_err());

        let nested_plist = r#"
        <plist version="1.0"><array><dict>
          <key>ConnectionName</key><string>Nested Safe</string>
          <key>Driver</key><string>PostgreSQL</string>
          <key>DatabaseHost</key><string>127.0.0.1</string>
          <key>DatabaseSocket</key><string>/var/run/postgresql</string>
          <key>OverSSH</key><false/>
          <key>ServerAddress</key><string>stale-bastion.invalid</string>
          <key>CustomOptions</key><dict><key>Driver</key><string>MySQL</string><key>DatabaseHost</key><string>wrong.invalid</string></dict>
        </dict></array></plist>
        "#;
        let nested_conns = import_tableplus_plist_xml(nested_plist).unwrap();
        assert_eq!(nested_conns.len(), 1);
        assert_eq!(nested_conns[0].engine, EngineKind::Postgres);
        assert_eq!(nested_conns[0].host, "127.0.0.1");
        assert!(nested_conns[0].ssh.is_none());
        assert_eq!(nested_conns[0].tls_mode, TlsMode::Prefer);
    }
}
